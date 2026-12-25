#!/usr/bin/env python3
"""Ziffernmodell der Taktangabe: liest zu jeder Fundstelle „Taktzahl“ des Erkennungsmodells, welche Zahl dort steht.

Aufruf: train_ziffern.py syn.npz echt.npz ziffern.onnx [Durchgänge]
Beide Dateien enthalten X (n × 28 × 36 Grauwerte, 8 px je Linienabstand, Zahl in der Mitte), Y (Klasse) und G (Werk).
Klassen: keine Zahl, 2, 3, 4, 5, 6, 7, 8, 9, 12, 16. Jedes fünfte Werk der echten Scans dient nur der Prüfung."""
import sys

import numpy as np
import torch
import torch.nn as nn

torch.manual_seed(0)
torch.set_num_threads(1)
W, H = 32, 24


class Net(nn.Module):
    def __init__(self):
        super().__init__()
        def b(i, o):
            return nn.Sequential(nn.Conv2d(i, o, 3, padding=1, bias=False), nn.BatchNorm2d(o), nn.ReLU(), nn.MaxPool2d(2))
        self.f = nn.Sequential(b(1, 12), b(12, 24), b(24, 32), nn.Flatten(), nn.Dropout(0.2), nn.Linear(32 * 4 * 3, 11))

    def forward(self, x):
        return self.f(x)


def batch(x, rnd=None):
    n = len(x)
    out = np.empty((n, 1, H, W), np.float32)
    for i in range(n):
        dx, dy = (2, 2) if rnd is None else (rnd.integers(0, 5), rnd.integers(0, 5))
        c = x[i, dy:dy + H, dx:dx + W].astype(np.float32) / 255
        if rnd is not None:
            c = np.clip((c - 0.5) * rnd.uniform(0.7, 1.4) + 0.5 + rnd.uniform(-0.12, 0.12) + rnd.normal(0, rnd.uniform(0, 0.06), c.shape), 0, 1)
        out[i, 0] = c
    return torch.from_numpy(out)


def main():
    syn, real = np.load(sys.argv[1]), np.load(sys.argv[2])
    works = sorted(set(real["G"]))
    hold = set(works[::5])
    te = np.array([g in hold for g in real["G"]])
    x = np.concatenate([syn["X"]] + [real["X"][~te]] * 3)
    y = np.concatenate([syn["Y"]] + [real["Y"][~te]] * 3)
    net, rnd = Net(), np.random.default_rng(0)
    n_ep = int(sys.argv[4]) if len(sys.argv) > 4 else 8
    opt = torch.optim.AdamW(net.parameters(), 2e-3, weight_decay=1e-3)
    sch = torch.optim.lr_scheduler.OneCycleLR(opt, 6e-3, total_steps=n_ep * (len(x) // 128 + 1))
    for ep in range(n_ep):
        net.train()
        p = rnd.permutation(len(x))
        for a in range(0, len(x), 128):
            i = p[a:a + 128]
            loss = nn.functional.cross_entropy(net(batch(x[i], rnd)), torch.from_numpy(y[i]).long(), label_smoothing=0.03)
            opt.zero_grad()
            loss.backward()
            opt.step()
            sch.step()
        net.eval()
        with torch.no_grad():
            q = net(batch(real["X"][te])).argmax(1).numpy()
        t = real["Y"][te]
        print(f"Durchgang {ep + 1}/{n_ep}: {100 * (q == t).mean():.1f} % von {len(t)}, Zahlen {100 * (q == t)[t > 0].mean():.1f} %", flush=True)
    torch.onnx.export(net, torch.zeros(1, 1, H, W), sys.argv[3], input_names=["x"], output_names=["y"], dynamic_axes={"x": {0: "n"}, "y": {0: "n"}}, opset_version=17, dynamo=False)
    if "Q" in real:
        with torch.no_grad():
            print("ohne Lösung:", np.bincount(net(batch(real["Q"])).argmax(1).numpy(), minlength=11))


main()
