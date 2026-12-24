#!/usr/bin/env python3
"""
RustEye License Plate (ALPR) Detection Helper
Supports persistent worker mode (`--worker`) and one-shot mode.
Uses OpenCV contour/morphology plate localization + Tesseract OCR
with Indonesian license plate normalization (e.g. `B 1234 ABC`).
"""
import base64
import json
import os
import re
import shutil
import subprocess
import sys

import cv2
import numpy as np

# Indonesian plate pattern: 1-2 letters + 1-4 digits + 0-3 letters
PLATE_RE = re.compile(r"^([A-Z]{1,2})(\d{1,4})([A-Z]{0,3})$")

# Valid Indonesian license plate regional prefixes
ID_PREFIXES = {
    "A", "B", "D", "E", "F", "G", "H", "K", "L", "M", "N", "P", "R", "S", "T", "W", "Z",
    "AA", "AB", "AD", "AE", "AG", "BA", "BB", "BD", "BE", "BG", "BH", "BK", "BL", "BM",
    "BN", "BP", "DA", "DB", "DC", "DD", "DE", "DG", "DH", "DK", "DL", "DM", "DN", "DP",
    "DR", "DS", "DT", "DW", "EA", "EB", "ED", "KB", "KH", "KT", "KU", "PA", "PB", "RI",
    "CD", "CC",
}

OSD_BLACKLIST = {
    "MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN",
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    "CAM", "IPC", "AM", "PM",
}

DIGIT_TO_LETTER = {"0": "O", "1": "I", "2": "Z", "5": "S", "8": "B"}
LETTER_TO_DIGIT = {"O": "0", "Q": "0", "D": "0", "I": "1", "L": "1", "Z": "2", "S": "5", "B": "8"}


def encode_jpeg_b64(img, quality=86):
    ok, buf = cv2.imencode(".jpg", img, [int(cv2.IMWRITE_JPEG_QUALITY), quality])
    if not ok:
        return ""
    return base64.b64encode(buf.tobytes()).decode("ascii")


def normalize_plate(raw_text):
    cleaned = re.sub(r"[^A-Z0-9]", "", raw_text.upper())
    if len(cleaned) < 4 or len(cleaned) > 10:
        return None

    m = PLATE_RE.match(cleaned)
    if not m:
        # Try light OCR confusion repair on prefix/middle/suffix
        # Find first digit run
        chars = list(cleaned)
        if chars and chars[0] in DIGIT_TO_LETTER:
            chars[0] = DIGIT_TO_LETTER[chars[0]]
        repaired = "".join(chars)
        m = PLATE_RE.match(repaired)
        if not m:
            return None

    prefix, digits, suffix = m.group(1), m.group(2), m.group(3)
    # Repair letters/digits in their respective slots
    prefix = "".join(DIGIT_TO_LETTER.get(c, c) for c in prefix)
    digits = "".join(LETTER_TO_DIGIT.get(c, c) for c in digits)
    suffix = "".join(DIGIT_TO_LETTER.get(c, c) for c in suffix)

    if prefix not in ID_PREFIXES:
        return None
    if not re.match(r"^[1-9]\d{0,3}$", digits):
        return None
    # Reject year-like OSD numbers (e.g. 2024..2030) with empty/OSD suffix
    if digits in {"2024", "2025", "2026", "2027", "2028", "2029", "2030"} and (not suffix or suffix in OSD_BLACKLIST):
        return None
    if suffix and (not re.match(r"^[A-Z]{1,3}$", suffix) or suffix in OSD_BLACKLIST):
        return None

    return f"{prefix} {digits} {suffix}".strip()


def run_tesseract(binary_img, psm="6"):
    ok, buf = cv2.imencode(".png", binary_img)
    if not ok:
        return ""
    try:
        proc = subprocess.run(
            [
                "tesseract",
                "stdin",
                "stdout",
                "--psm",
                str(psm),
                "-c",
                "tessedit_char_whitelist=ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 ",
            ],
            input=buf.tobytes(),
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            timeout=2.5,
        )
        if proc.returncode != 0:
            return ""
        return proc.stdout.decode("utf-8", errors="ignore").strip()
    except Exception:
        return ""


CCT_ALPHABET = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_"

class PlateEngine:
    def __init__(
        self,
        model_path="models/plate_detector_yolov9s_608.onnx",
        ocr_model_path="models/plate_ocr_cct_global.onnx",
    ):
        self.has_tesseract = shutil.which("tesseract") is not None
        self.prev_gray = {}
        self.yolo_net = None
        self.ocr_net = None
        self.yolo_size = 608

        if os.path.isfile(model_path):
            try:
                self.yolo_net = cv2.dnn.readNetFromONNX(model_path)
                self.yolo_size = 608 if "608" in model_path else 384
            except Exception as exc:
                sys.stderr.write(f"YOLOv9-608 plate model unavailable: {exc}\n")

        if self.yolo_net is None and os.path.isfile("models/plate_detector_yolov9t.onnx"):
            try:
                self.yolo_net = cv2.dnn.readNetFromONNX("models/plate_detector_yolov9t.onnx")
                self.yolo_size = 384
            except Exception as exc:
                sys.stderr.write(f"YOLOv9-384 plate model unavailable, falling back to contours: {exc}\n")

        if os.path.isfile(ocr_model_path):
            try:
                self.ocr_net = cv2.dnn.readNetFromONNX(ocr_model_path)
            except Exception as exc:
                sys.stderr.write(f"CCT plate OCR model unavailable, falling back to tesseract: {exc}\n")

    def _detect_with_yolo(self, img, conf_threshold=0.35):
        h, w = img.shape[:2]
        size = self.yolo_size
        scale = min(size / float(w), size / float(h))
        nw, nh = int(round(w * scale)), int(round(h * scale))
        resized = cv2.resize(img, (nw, nh), interpolation=cv2.INTER_LINEAR)

        canvas = np.full((size, size, 3), 114, dtype=np.uint8)
        pad_x = (size - nw) // 2
        pad_y = (size - nh) // 2
        canvas[pad_y : pad_y + nh, pad_x : pad_x + nw] = resized

        blob = cv2.dnn.blobFromImage(
            canvas, scalefactor=1.0 / 255.0, size=(size, size), swapRB=True, crop=False
        )
        self.yolo_net.setInput(blob)
        out = self.yolo_net.forward()
        if out is None or out.size == 0:
            return []

        rows = out.reshape(-1, 7)
        results = []
        for row in rows:
            score = float(row[6])
            if score < conf_threshold:
                continue
            x1 = (float(row[1]) - pad_x) / scale
            y1 = (float(row[2]) - pad_y) / scale
            x2 = (float(row[3]) - pad_x) / scale
            y2 = (float(row[4]) - pad_y) / scale

            # Slight 6% padding for clean OCR edges
            bw = x2 - x1
            bh = y2 - y1
            if bw < 16 or bh < 8:
                continue
            px = bw * 0.06
            py = bh * 0.06
            ix1 = int(max(0, round(x1 - px)))
            iy1 = int(max(0, round(y1 - py)))
            ix2 = int(min(w, round(x2 + px)))
            iy2 = int(min(h, round(y2 + py)))
            if ix2 > ix1 and iy2 > iy1:
                results.append((score, ix1, iy1, ix2 - ix1, iy2 - iy1))

        results.sort(key=lambda r: r[0], reverse=True)
        return [(x, y, bw, bh) for (_, x, y, bw, bh) in results[:10]]

    def _has_motion(self, camera_id, img):
        small = cv2.resize(img, (160, 90), interpolation=cv2.INTER_AREA)
        gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)
        gray = cv2.GaussianBlur(gray, (5, 5), 0)
        prev = self.prev_gray.get(camera_id)
        self.prev_gray[camera_id] = gray
        if prev is None:
            return True
        diff = cv2.absdiff(prev, gray)
        ratio = float(np.count_nonzero(diff > 20)) / float(gray.size)
        return ratio >= 0.008

    def _find_plate_candidates(self, img):
        h, w = img.shape[:2]
        gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
        blur = cv2.bilateralFilter(gray, 9, 65, 65)

        # Combine Canny edges + TopHat/BlackHat morphology for both white & black plates
        rect_k = cv2.getStructuringElement(cv2.MORPH_RECT, (15, 5))
        tophat = cv2.morphologyEx(blur, cv2.MORPH_TOPHAT, rect_k)
        blackhat = cv2.morphologyEx(blur, cv2.MORPH_BLACKHAT, rect_k)
        morph = cv2.max(tophat, blackhat)
        _, morph_bin = cv2.threshold(morph, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)
        edged = cv2.Canny(blur, 35, 160)
        combined = cv2.bitwise_or(edged, morph_bin)

        close_k = cv2.getStructuringElement(cv2.MORPH_RECT, (15, 5))
        closed = cv2.morphologyEx(combined, cv2.MORPH_CLOSE, close_k)

        contours, _ = cv2.findContours(closed, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
        candidates = []
        min_w = max(40, int(w * 0.025))
        max_w = int(w * 0.45)
        min_h = max(16, int(h * 0.015))
        max_h = int(h * 0.28)

        osd_top_y = int(h * 0.12)
        osd_bottom_y = int(h * 0.95)

        for cnt in contours:
            x, y, bw, bh = cv2.boundingRect(cnt)
            # Ignore top/bottom CCTV OSD timestamp & camera name zones
            if y < osd_top_y or (y + bh) > osd_bottom_y:
                continue
            if bw < min_w or bw > max_w or bh < min_h or bh > max_h:
                continue
            aspect = bw / float(bh)
            # 1.3..5.5 covers both motorcycle plates (squarer, 2-line) and car plates (wider)
            if 1.3 <= aspect <= 5.5:
                area = bw * bh
                candidates.append((area, x, y, bw, bh))

        candidates.sort(key=lambda c: c[0], reverse=True)
        return [(x, y, bw, bh) for (_, x, y, bw, bh) in candidates[:12]]

    def _ocr_with_cct(self, crop, min_char_conf=0.50):
        if self.ocr_net is None or crop is None or crop.size == 0:
            return None
        try:
            rgb = cv2.cvtColor(crop, cv2.COLOR_BGR2RGB)
            resized = cv2.resize(rgb, (128, 64), interpolation=cv2.INTER_LINEAR).astype(np.uint8)
            blob = np.expand_dims(resized, axis=0)
            self.ocr_net.setInput(blob)
            out = self.ocr_net.forward()
            probs = out.reshape(9, len(CCT_ALPHABET))
            idx = np.argmax(probs, axis=1)
            max_probs = np.max(probs, axis=1)
            chars = []
            confs = []
            for i, p in zip(idx, max_probs):
                ch = CCT_ALPHABET[int(i)]
                if ch != "_":
                    chars.append(ch)
                    confs.append(float(p))
            if not chars or (sum(confs) / len(confs)) < min_char_conf:
                return None
            raw_text = "".join(chars)
            return normalize_plate(raw_text)
        except Exception:
            return None

    def _ocr_crop(self, crop):
        # 1. Prefer CCT Global ONNX Plate OCR (fast, accurate on 2-line Indonesian motorcycle plates)
        cct_plate = self._ocr_with_cct(crop)
        if cct_plate:
            return cct_plate

        if not self.has_tesseract:
            return None

        # 2. Fallback to Tesseract OCR
        _ch, cw = crop.shape[:2]
        gray = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY)
        scale = 3.0 if cw < 140 else (2.0 if cw < 240 else 1.0)
        if scale > 1.0:
            gray = cv2.resize(gray, None, fx=scale, fy=scale, interpolation=cv2.INTER_CUBIC)

        # Top 75% strips the bottom expiry date (e.g. `08·28`) on Indonesian plates
        top_part = gray[: max(10, int(gray.shape[0] * 0.75)), :]

        for region, psm in ((top_part, "7"), (gray, "6")):
            _, otsu = cv2.threshold(region, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)
            for variant in (otsu, cv2.bitwise_not(otsu)):
                text = run_tesseract(variant, psm=psm)
                for line in text.splitlines():
                    plate = normalize_plate(line)
                    if plate:
                        return plate
        return None

    def process_jpeg(self, raw_bytes, camera_id="", motion_check=False):
        if not raw_bytes or (self.ocr_net is None and not self.has_tesseract):
            return {"plates": [], "annotated_jpeg_b64": "", "skipped_static": False}

        arr = np.frombuffer(raw_bytes, dtype=np.uint8)
        img = cv2.imdecode(arr, cv2.IMREAD_COLOR)
        if img is None:
            return {"plates": [], "annotated_jpeg_b64": "", "skipped_static": False}

        if motion_check and camera_id and not self._has_motion(camera_id, img):
            return {"plates": [], "annotated_jpeg_b64": "", "skipped_static": True}

        h, w = img.shape[:2]
        if self.yolo_net is not None:
            candidates = self._detect_with_yolo(img, conf_threshold=0.28)
        else:
            candidates = self._find_plate_candidates(img)
        if not candidates:
            return {"plates": [], "annotated_jpeg_b64": "", "skipped_static": False}

        annotated = img.copy()
        plates_out = []
        seen = set()

        for x, y, bw, bh in candidates:
            crop = img[y : y + bh, x : x + bw]
            plate_text = self._ocr_crop(crop)
            if not plate_text or plate_text in seen:
                continue
            seen.add(plate_text)

            color = (245, 158, 11)  # amber BGR
            thickness = max(2, int(round(min(w, h) / 300.0)))
            cv2.rectangle(annotated, (x, y), (x + bw, y + bh), color, thickness)
            font_scale = max(0.55, min(1.0, min(w, h) / 720.0))
            (tw, th), _ = cv2.getTextSize(plate_text, cv2.FONT_HERSHEY_SIMPLEX, font_scale, 2)
            ly = max(th + 8, y - 6)
            cv2.rectangle(annotated, (x, ly - th - 6), (x + tw + 10, ly + 2), color, -1)
            cv2.putText(
                annotated,
                plate_text,
                (x + 5, ly - 3),
                cv2.FONT_HERSHEY_SIMPLEX,
                font_scale,
                (15, 23, 42),
                2,
                cv2.LINE_AA,
            )

            plates_out.append(
                {
                    "x": x,
                    "y": y,
                    "w": bw,
                    "h": bh,
                    "plate_number": plate_text,
                    "confidence": 0.85,
                    "crop_jpeg_b64": encode_jpeg_b64(crop, quality=90),
                }
            )

        if not plates_out:
            return {"plates": [], "annotated_jpeg_b64": "", "skipped_static": False}

        if w > 1280:
            ratio = 1280.0 / float(w)
            annotated = cv2.resize(annotated, (1280, int(h * ratio)), interpolation=cv2.INTER_AREA)

        return {
            "plates": plates_out,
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
            sys.stderr.write(f"Plate worker error: {exc}\n")
            result = {"plates": [], "annotated_jpeg_b64": "", "skipped_static": False}
        sys.stdout.write(json.dumps(result) + "\n")
        sys.stdout.flush()


def main():
    worker_mode = "--worker" in sys.argv[1:]
    engine = PlateEngine()
    if worker_mode:
        run_worker(engine)
    else:
        raw = sys.stdin.buffer.read()
        print(json.dumps(engine.process_jpeg(raw)))


if __name__ == "__main__":
    main()
