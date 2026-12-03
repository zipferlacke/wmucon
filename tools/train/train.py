#!/usr/bin/env python3
"""Zeichen-Klassifikator trainieren und als ONNX exportieren.

  python3 train.py ausschnitte.npz modell.onnx [epochen] [start.pt]

Eingabe: 1 × 64 × 40 Graustufen (0 = Tinte, 1 = Papier), 8 px je Linienabstand.
Ausgabe: Logits je Klasse (Reihenfolge wie in labels.json).
"""
import sys
import time

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

from device import pick_device

dev = pick_device()
torch.manual_seed(0)
data = np.load(sys.argv[1])
out = sys.argv[2]
epochs = int(sys.argv[3]) if len(sys.argv) > 3 else 10
X, Y, G = data["x"], data["y"].astype(np.int64), data["g"]
classes = list(data["classes"])
n_cls = len(classes)
val = G < 12  # ~12 % der Stücke nur zum Prüfen
xt, yt, xv, yv = X[~val], Y[~val], X[val], Y[val]
print(f"Training {len(xt)}, Prüfung {len(xv)}, {n_cls} Klassen")
counts = np.bincount(yt, minlength=n_cls).astype(np.float32)
for c, n in zip(classes, counts):
    print(f"  {c:18s} {int(n)}")
w = 1.0 / np.sqrt(np.maximum(counts, 20))
w = torch.tensor(w / w.mean(), dtype=torch.float32, device=dev)


class Net(nn.Module):
    def __init__(self, n):
        super().__init__()

        def block(i, o):
            return nn.Sequential(nn.Conv2d(i, o, 3, padding=1, bias=False), nn.BatchNorm2d(o), nn.ReLU(inplace=True),
                                 nn.Conv2d(o, o, 3, padding=1, bias=False), nn.BatchNorm2d(o), nn.ReLU(inplace=True))

        self.b1, self.b2, self.b3 = block(1, 16), block(16, 32), block(32, 64)
        self.b4 = nn.Sequential(nn.Conv2d(64, 96, 3, padding=1, bias=False), nn.BatchNorm2d(96), nn.ReLU(inplace=True))
        self.fc = nn.Linear(96, n)

    def forward(self, x):
        x = F.max_pool2d(self.b1(x), 2)  # 32 × 20
        x = F.max_pool2d(self.b2(x), 2)  # 16 × 10
        x = F.max_pool2d(self.b3(x), 2)  # 8 × 5
        x = self.b4(x)
        x = torch.flatten(F.adaptive_avg_pool2d(x, 1), 1)
        return self.fc(x)


net = Net(n_cls)
if len(sys.argv) > 4:  # weitertrainieren
    net.load_state_dict(torch.load(sys.argv[4], map_location="cpu"))
net.to(dev)
print(sum(p.numel() for p in net.parameters()), "Parameter")
opt = torch.optim.AdamW(net.parameters(), lr=2e-3, weight_decay=1e-4)
steps = epochs * (len(xt) // 256 + 1)
sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=3e-3, total_steps=steps, pct_start=0.15)


def batch_tensor(xb, train):
    x = torch.from_numpy(xb).float().unsqueeze(1) / 255.0
    if train:
        # Helligkeit/Kontrast, leichte Verschiebung
        b = x.shape[0]
        x = x * torch.empty(b, 1, 1, 1).uniform_(0.8, 1.15) + torch.empty(b, 1, 1, 1).uniform_(-0.1, 0.1)
        if np.random.rand() < 0.5:
            dx, dy = np.random.randint(-2, 3), np.random.randint(-3, 4)
            x = torch.roll(x, shifts=(dy, dx), dims=(2, 3))
        x = x.clamp(0, 1)
    return x.to(dev)


def evaluate():
    net.eval()
    pred = []
    with torch.no_grad():
        for i in range(0, len(xv), 1024):
            pred.append(net(batch_tensor(xv[i:i + 1024], False)).argmax(1).cpu().numpy())
    net.train()
    pred = np.concatenate(pred) if pred else np.array([])
    return pred


for ep in range(epochs):
    t0 = time.time()
    perm = np.random.permutation(len(xt))
    tot, n = 0.0, 0
    for i in range(0, len(perm), 256):
        idx = perm[i:i + 256]
        x = batch_tensor(xt[idx], True)
        y = torch.from_numpy(yt[idx]).to(dev)
        loss = F.cross_entropy(net(x), y, weight=w, label_smoothing=0.05)
        opt.zero_grad()
        loss.backward()
        opt.step()
        sched.step()
        tot += loss.item() * len(idx)
        n += len(idx)
    pred = evaluate()
    acc = (pred == yv).mean() if len(yv) else 0
    print(f"Epoche {ep + 1}: Verlust {tot / n:.3f}, Prüfgenauigkeit {acc * 100:.2f} % ({time.time() - t0:.0f} s)", flush=True)

pred = evaluate()
print("\nJe Klasse (Prüfmenge):")
for c in range(n_cls):
    m = yv == c
    if m.sum():
        wrong = np.bincount(pred[m][pred[m] != c], minlength=n_cls)
        top = ", ".join(f"{classes[k]} {wrong[k]}" for k in np.argsort(-wrong)[:3] if wrong[k])
        print(f"  {classes[c]:18s} {(pred[m] == c).mean() * 100:6.2f} %  n={m.sum():6d}  {top}")
net.eval().cpu()
torch.save(net.state_dict(), out.replace(".onnx", ".pt"))
torch.onnx.export(net, torch.zeros(1, 1, 64, 40), out, input_names=["input"], output_names=["logits"],
                  dynamic_axes={"input": {0: "n"}, "logits": {0: "n"}}, opset_version=13, dynamo=False)
print("exportiert:", out)
