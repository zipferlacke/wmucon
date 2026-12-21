"""Gemeinsame Bildverschlechterung (Scan/Foto) und Kontrastangleichung für die Trainingsausschnitte."""
import io

import cv2
import numpy as np
from PIL import Image


def norm_crop(c):
    """Kontrast je Ausschnitt angleichen (wie in der Engine): 2. bzw. 98. Perzentil → 0 / 255."""
    lo, hi = np.percentile(c, 2), np.percentile(c, 98)
    if hi - lo < 25:
        lo = min(lo, hi - 25)
    return np.clip((c.astype(np.float32) - lo) * 255.0 / max(hi - lo, 1), 0, 255).astype(np.uint8)


def degrade(img, rnd, nrng):
    """Seite verschlechtern; liefert Bild und 3×3-Abbildung für Koordinaten."""
    h, w = img.shape
    # Auflösung: Linienabstand zwischen ~5,5 und ~13 px
    s = rnd.uniform(0.45, 1.05)
    # andere Stichbilder: etwas breiter/schmaler, leicht geschert
    ax = rnd.uniform(0.88, 1.12)
    sh = rnd.uniform(-0.06, 0.06)
    M = np.array([[s * ax, s * sh, 0], [0, s, 0], [0, 0, 1]], dtype=np.float64)
    nw, nh = int(w * s * ax + abs(sh) * h * s), int(h * s)
    # Drehung + leichte Perspektive
    ang = np.deg2rad(rnd.uniform(-2.0, 2.0) if rnd.random() < 0.85 else rnd.uniform(-5, 5))
    cx, cy = nw / 2, nh / 2
    R = np.array([[np.cos(ang), -np.sin(ang), cx - cx * np.cos(ang) + cy * np.sin(ang)],
                  [np.sin(ang), np.cos(ang), cy - cx * np.sin(ang) - cy * np.cos(ang)], [0, 0, 1]])
    M = R @ M
    if rnd.random() < 0.5:
        d = lambda: rnd.uniform(-0.025, 0.025)
        srcq = np.float32([[0, 0], [nw, 0], [nw, nh], [0, nh]])
        dstq = np.float32([[nw * d(), nh * d()], [nw * (1 + d()), nh * d()], [nw * (1 + d()), nh * (1 + d())], [nw * d(), nh * (1 + d())]])
        P = cv2.getPerspectiveTransform(srcq, dstq)
        M = P @ M
    src_img = img
    # Strichstärke wie bei alten Drucken / Kopien: dicker oder dünner
    r = rnd.random()
    if r < 0.25:
        src_img = cv2.erode(img, np.ones((2, 2), np.uint8) if rnd.random() < 0.6 else np.ones((3, 3), np.uint8))
    elif r < 0.4:
        src_img = cv2.dilate(img, np.ones((2, 2), np.uint8))
    warped = cv2.warpPerspective(src_img, M, (nw, nh), flags=cv2.INTER_AREA if s < 0.8 else cv2.INTER_LINEAR, borderValue=255)
    a = warped.astype(np.float32) / 255.0  # 1 = Papier, 0 = Tinte
    # Tinte: nicht ganz schwarz, Papier: nicht ganz weiß, mit Farbverlauf / ungleichmäßigem Licht
    ink = rnd.uniform(0, 90)
    yy, xx = np.mgrid[0:nh, 0:nw].astype(np.float32)
    paper = rnd.uniform(185, 250) + rnd.uniform(-35, 15) * (
        np.cos((xx / nw - rnd.random()) * rnd.uniform(1, 3.5)) * np.cos((yy / nh - rnd.random()) * rnd.uniform(1, 3)))
    if rnd.random() < 0.3:  # Schatten am Rand (Buchfalz / Foto)
        paper -= rnd.uniform(20, 70) * np.exp(-(xx if rnd.random() < 0.5 else nw - xx) / (nw * rnd.uniform(0.03, 0.12)))
    g = ink + a * (paper - ink)
    # Papierstruktur + Rauschen
    g += nrng.normal(0, rnd.uniform(1.5, 12), g.shape)
    if rnd.random() < 0.5:
        lowf = cv2.resize(nrng.normal(0, 1, (max(nh // 40, 2), max(nw // 40, 2))).astype(np.float32), (nw, nh))
        g += lowf * rnd.uniform(2, 10)
    # Flecken / Staub
    for _ in range(int(rnd.uniform(0, 60) * (nw * nh) / 2e6)):
        r = rnd.uniform(0.5, 3.5)
        cv2.circle(g, (rnd.randrange(nw), rnd.randrange(nh)), int(r), float(rnd.uniform(ink, ink + 80)), -1)
    # alte Drucke: durchscheinende Rückseite (gespiegelt, blass) und ausgefranste, unterbrochene Striche
    if rnd.random() < 0.2:
        back = cv2.flip(cv2.resize(warped, (nw, nh)), 1).astype(np.float32) / 255.0
        g -= (1.0 - back) * rnd.uniform(8, 35)
    if rnd.random() < 0.25:
        holes = cv2.resize(nrng.random((max(nh // 3, 2), max(nw // 3, 2))).astype(np.float32), (nw, nh), interpolation=cv2.INTER_NEAREST)
        g = np.where((holes < rnd.uniform(0.03, 0.12)) & (a < 0.5), paper * rnd.uniform(0.75, 0.95), g)
    if rnd.random() < 0.6:
        g = cv2.GaussianBlur(g, (0, 0), rnd.uniform(0.3, 1.2))
    # Handyfoto: leichte Bewegungsunschärfe in eine Richtung
    if rnd.random() < 0.12:
        k = rnd.randint(3, 5)
        kern = np.zeros((k, k), np.float32)
        kern[k // 2, :] = 1.0 / k
        if rnd.random() < 0.5:
            kern = kern.T
        g = cv2.filter2D(g, -1, kern)
    # Scanner mit Schwellwert (reines Schwarz-Weiß), manchmal
    if rnd.random() < 0.12:
        t = rnd.uniform(110, 170)
        g = np.where(g < t, rnd.uniform(0, 40), rnd.uniform(215, 255)).astype(np.float32)
    g = np.clip(g, 0, 255).astype(np.uint8)
    if rnd.random() < 0.7:
        buf = io.BytesIO()
        Image.fromarray(g).save(buf, "JPEG", quality=rnd.randint(35, 92))
        g = np.asarray(Image.open(io.BytesIO(buf.getvalue())).convert("L"))
    return g, M, s
