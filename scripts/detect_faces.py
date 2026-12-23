#!/usr/bin/env python3
"""
RustEye Face Detection Helper
Reads a JPEG image from stdin, detects faces via OpenCV YuNet ONNX
(with automatic Haar Cascade fallback), draws bounding boxes on the frame,
crops each detected face, and outputs JSON to stdout.
"""
import base64
import json
import os
import sys

import cv2
import numpy as np


def encode_jpeg_b64(img, quality=88):
    ok, buf = cv2.imencode(".jpg", img, [int(cv2.IMWRITE_JPEG_QUALITY), quality])
    if not ok:
        return ""
    return base64.b64encode(buf.tobytes()).decode("ascii")


def detect_with_yunet(img, model_path, score_threshold):
    h, w = img.shape[:2]
    # Limit detection resolution to 1280px for sharper distant CCTV faces while keeping CPU fast
    max_dim = 1280
    scale = 1.0
    work_img = img
    if max(h, w) > max_dim:
        scale = max_dim / float(max(h, w))
        work_img = cv2.resize(img, (int(w * scale), int(h * scale)), interpolation=cv2.INTER_AREA)

    wh, ww = work_img.shape[:2]
    detector = cv2.FaceDetectorYN.create(
        model_path,
        "",
        (ww, wh),
        score_threshold,
        0.3,
        20,
    )
    _, raw_faces = detector.detect(work_img)
    results = []
    if raw_faces is None:
        return results

    inv_scale = 1.0 / scale
    for row in raw_faces:
        x = int(max(0, round(row[0] * inv_scale)))
        y = int(max(0, round(row[1] * inv_scale)))
        bw = int(round(row[2] * inv_scale))
        bh = int(round(row[3] * inv_scale))
        score = float(row[-1])
        if bw < 18 or bh < 18:
            continue
        x2 = min(w, x + bw)
        y2 = min(h, y + bh)
        if x2 <= x or y2 <= y:
            continue
        results.append((x, y, x2 - x, y2 - y, score))
    return results


def detect_with_haar(img):
    candidates = []
    data_mod = getattr(cv2, "data", None)
    if data_mod is not None and getattr(data_mod, "haarcascades", None):
        candidates.append(os.path.join(data_mod.haarcascades, "haarcascade_frontalface_default.xml"))
    candidates.append("/usr/share/opencv4/haarcascades/haarcascade_frontalface_default.xml")
    candidates.append("/usr/share/opencv/haarcascades/haarcascade_frontalface_default.xml")

    cascade_path = next((p for p in candidates if os.path.isfile(p)), None)
    if not cascade_path:
        return []
    gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
    cascade = cv2.CascadeClassifier(cascade_path)
    rects = cascade.detectMultiScale(gray, scaleFactor=1.15, minNeighbors=5, minSize=(30, 30))
    return [(int(x), int(y), int(w), int(h), 0.80) for (x, y, w, h) in rects]


def main():
    model_path = sys.argv[1] if len(sys.argv) > 1 else "models/face_detection_yunet_2023mar.onnx"
    score_threshold = float(sys.argv[2]) if len(sys.argv) > 2 else 0.55

    raw = sys.stdin.buffer.read()
    if not raw:
        print(json.dumps({"faces": [], "annotated_jpeg_b64": ""}))
        return

    arr = np.frombuffer(raw, dtype=np.uint8)
    img = cv2.imdecode(arr, cv2.IMREAD_COLOR)
    if img is None:
        print(json.dumps({"faces": [], "annotated_jpeg_b64": ""}))
        return

    boxes = []
    if os.path.isfile(model_path) and hasattr(cv2, "FaceDetectorYN"):
        try:
            boxes = detect_with_yunet(img, model_path, score_threshold)
        except Exception as exc:
            sys.stderr.write(f"YuNet unavailable, falling back to Haar cascade: {exc}\n")
            boxes = detect_with_haar(img)
    else:
        boxes = detect_with_haar(img)

    if not boxes:
        print(json.dumps({"faces": [], "annotated_jpeg_b64": ""}))
        return

    # Sort highest confidence first
    boxes.sort(key=lambda b: b[4], reverse=True)

    h, w = img.shape[:2]
    annotated = img.copy()
    faces_out = []

    for x, y, bw, bh, score in boxes:
        # Draw clean bounding box and confidence pill on full frame
        color = (129, 185, 16)  # emerald BGR
        thickness = max(2, int(round(min(w, h) / 300.0)))
        cv2.rectangle(annotated, (x, y), (x + bw, y + bh), color, thickness)
        label = f"Wajah {int(round(score * 100))}%"
        font_scale = max(0.5, min(1.0, min(w, h) / 720.0))
        (tw, th), _ = cv2.getTextSize(label, cv2.FONT_HERSHEY_SIMPLEX, font_scale, 2)
        ly = max(th + 8, y - 6)
        cv2.rectangle(annotated, (x, ly - th - 6), (x + tw + 10, ly + 2), color, -1)
        cv2.putText(
            annotated,
            label,
            (x + 5, ly - 3),
            cv2.FONT_HERSHEY_SIMPLEX,
            font_scale,
            (15, 23, 42),
            2,
            cv2.LINE_AA,
        )

        # Crop face with 30% horizontal / 35% vertical padding so head/chin are cleanly framed
        pad_x = int(bw * 0.30)
        pad_y = int(bh * 0.35)
        cx1 = max(0, x - pad_x)
        cy1 = max(0, y - pad_y)
        cx2 = min(w, x + bw + pad_x)
        cy2 = min(h, y + bh + pad_y)
        crop = img[cy1:cy2, cx1:cx2]

        faces_out.append(
            {
                "x": x,
                "y": y,
                "w": bw,
                "h": bh,
                "score": round(score, 4),
                "crop_jpeg_b64": encode_jpeg_b64(crop, quality=90),
            }
        )

    # Cap annotated frame width to 1280px to save storage
    if w > 1280:
        ratio = 1280.0 / float(w)
        annotated = cv2.resize(annotated, (1280, int(h * ratio)), interpolation=cv2.INTER_AREA)

    print(
        json.dumps(
            {
                "faces": faces_out,
                "annotated_jpeg_b64": encode_jpeg_b64(annotated, quality=84),
            }
        )
    )


if __name__ == "__main__":
    main()
