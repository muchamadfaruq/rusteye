#!/usr/bin/env python3
"""
RustEye Face Detection Helper
Supports two modes:
1. Persistent worker mode (`--worker`):
   Loads YuNet ONNX once and serves line-delimited JSON requests on stdin/stdout:
   Request:  {"camera_id": "...", "jpeg_b64": "...", "motion_check": true}
   Response: {"faces": [...], "annotated_jpeg_b64": "...", "skipped_static": false}
2. One-shot mode (default):
   Reads raw JPEG bytes from stdin and outputs JSON to stdout.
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


class FaceEngine:
    def __init__(self, model_path, score_threshold):
        self.model_path = model_path
        self.score_threshold = score_threshold
        self.yunet = None
        self.yunet_size = None
        self.sface = None
        self.haar = None
        self.prev_gray = {}
        self.prev_had_face = {}

        if os.path.isfile(model_path) and hasattr(cv2, "FaceDetectorYN"):
            try:
                self.yunet = cv2.FaceDetectorYN.create(
                    model_path,
                    "",
                    (320, 320),
                    score_threshold,
                    0.3,
                    20,
                )
                self.yunet_size = (320, 320)
            except Exception as exc:
                sys.stderr.write(f"YuNet unavailable, falling back to Haar cascade: {exc}\n")

        # Auto-load SFace ONNX if present alongside YuNet model
        sface_path = os.path.join(
            os.path.dirname(model_path) or "models",
            "face_recognition_sface_2021dec.onnx",
        )
        if os.path.isfile(sface_path) and hasattr(cv2, "FaceRecognizerSF"):
            try:
                self.sface = cv2.FaceRecognizerSF.create(sface_path, "")
            except Exception as exc:
                sys.stderr.write(f"SFace unavailable, using lightweight fallback: {exc}\n")

        if self.yunet is None:
            self._init_haar()

    def _init_haar(self):
        candidates = []
        data_mod = getattr(cv2, "data", None)
        if data_mod is not None and getattr(data_mod, "haarcascades", None):
            candidates.append(
                os.path.join(data_mod.haarcascades, "haarcascade_frontalface_default.xml")
            )
        candidates.append("/usr/share/opencv4/haarcascades/haarcascade_frontalface_default.xml")
        candidates.append("/usr/share/opencv/haarcascades/haarcascade_frontalface_default.xml")
        cascade_path = next((p for p in candidates if os.path.isfile(p)), None)
        if cascade_path:
            self.haar = cv2.CascadeClassifier(cascade_path)

    def _has_motion(self, camera_id, img):
        small = cv2.resize(img, (160, 90), interpolation=cv2.INTER_AREA)
        gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)
        gray = cv2.GaussianBlur(gray, (5, 5), 0)

        prev = self.prev_gray.get(camera_id)
        self.prev_gray[camera_id] = gray

        if prev is None:
            return True

        diff = cv2.absdiff(prev, gray)
        changed = int(np.count_nonzero(diff > 20))
        ratio = changed / float(gray.size)
        return ratio >= 0.008

    def _detect_boxes(self, img):
        h, w = img.shape[:2]
        if self.yunet is not None:
            max_dim = 1280
            scale = 1.0
            work_img = img
            if max(h, w) > max_dim:
                scale = max_dim / float(max(h, w))
                work_img = cv2.resize(
                    img, (int(w * scale), int(h * scale)), interpolation=cv2.INTER_AREA
                )
            wh, ww = work_img.shape[:2]
            if self.yunet_size != (ww, wh):
                self.yunet.setInputSize((ww, wh))
                self.yunet_size = (ww, wh)
            _, raw_faces = self.yunet.detect(work_img)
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
                results.append((x, y, x2 - x, y2 - y, score, row))
            return results

        if self.haar is not None:
            gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
            rects = self.haar.detectMultiScale(
                gray, scaleFactor=1.15, minNeighbors=5, minSize=(30, 30)
            )
            return [(int(x), int(y), int(bw), int(bh), 0.80, None) for (x, y, bw, bh) in rects]

        return []

    def _extract_embedding(self, img, crop, raw_row):
        # Prefer SFace 128-dim L2-normalized embedding when model is present
        if self.sface is not None and raw_row is not None:
            try:
                aligned = self.sface.alignCrop(img, raw_row)
                feat = self.sface.feature(aligned).flatten().astype(np.float32)
                norm = float(np.linalg.norm(feat))
                if norm > 1e-6:
                    feat = feat / norm
                return [round(float(v), 5) for v in feat]
            except Exception:
                pass

        # Lightweight 64-dim normalized appearance descriptor fallback
        if crop is not None and crop.size > 0:
            gray = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY)
            small = cv2.resize(gray, (8, 8), interpolation=cv2.INTER_AREA).astype(np.float32)
            small = small - float(np.mean(small))
            vec = small.flatten()
            norm = float(np.linalg.norm(vec))
            if norm > 1e-6:
                vec = vec / norm
            return [round(float(v), 5) for v in vec]
        return []

    def process_jpeg(self, raw_bytes, camera_id="", motion_check=False):
        if not raw_bytes:
            return {"faces": [], "annotated_jpeg_b64": "", "skipped_static": False}

        arr = np.frombuffer(raw_bytes, dtype=np.uint8)
        img = cv2.imdecode(arr, cv2.IMREAD_COLOR)
        if img is None:
            return {"faces": [], "annotated_jpeg_b64": "", "skipped_static": False}

        # Skip AI inference if scene is static and previous frame had no face
        if motion_check and camera_id:
            moved = self._has_motion(camera_id, img)
            if not moved and not self.prev_had_face.get(camera_id, False):
                return {"faces": [], "annotated_jpeg_b64": "", "skipped_static": True}

        boxes = self._detect_boxes(img)
        if camera_id:
            self.prev_had_face[camera_id] = bool(boxes)

        if not boxes:
            return {"faces": [], "annotated_jpeg_b64": "", "skipped_static": False}

        boxes.sort(key=lambda b: b[4], reverse=True)
        h, w = img.shape[:2]
        annotated = img.copy()
        faces_out = []

        for x, y, bw, bh, score, raw_row in boxes:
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

            pad_x = int(bw * 0.30)
            pad_y = int(bh * 0.35)
            cx1 = max(0, x - pad_x)
            cy1 = max(0, y - pad_y)
            cx2 = min(w, x + bw + pad_x)
            cy2 = min(h, y + bh + pad_y)
            crop = img[cy1:cy2, cx1:cx2]

            embedding = self._extract_embedding(img, crop, raw_row)
            faces_out.append(
                {
                    "x": x,
                    "y": y,
                    "w": bw,
                    "h": bh,
                    "score": round(score, 4),
                    "crop_jpeg_b64": encode_jpeg_b64(crop, quality=90),
                    "embedding": embedding,
                }
            )

        if w > 1280:
            ratio = 1280.0 / float(w)
            annotated = cv2.resize(annotated, (1280, int(h * ratio)), interpolation=cv2.INTER_AREA)

        return {
            "faces": faces_out,
            "annotated_jpeg_b64": encode_jpeg_b64(annotated, quality=84),
            "skipped_static": False,
        }


def run_worker(engine):
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            jpeg_b64 = req.get("jpeg_b64", "")
            camera_id = req.get("camera_id", "")
            motion_check = bool(req.get("motion_check", False))
            raw = base64.b64decode(jpeg_b64) if jpeg_b64 else b""
            result = engine.process_jpeg(raw, camera_id=camera_id, motion_check=motion_check)
        except Exception as exc:
            sys.stderr.write(f"Worker frame error: {exc}\n")
            result = {"faces": [], "annotated_jpeg_b64": "", "skipped_static": False}
        sys.stdout.write(json.dumps(result) + "\n")
        sys.stdout.flush()


def main():
    args = sys.argv[1:]
    worker_mode = "--worker" in args
    pos_args = [a for a in args if a != "--worker"]

    model_path = pos_args[0] if len(pos_args) > 0 else "models/face_detection_yunet_2023mar.onnx"
    score_threshold = float(pos_args[1]) if len(pos_args) > 1 else 0.55

    engine = FaceEngine(model_path, score_threshold)

    if worker_mode:
        run_worker(engine)
    else:
        raw = sys.stdin.buffer.read()
        result = engine.process_jpeg(raw)
        print(json.dumps(result))


if __name__ == "__main__":
    main()
