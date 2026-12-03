"""Rechengerät für das Training wählen: NVIDIA (CUDA), Apple-GPU (MPS, macOS) oder CPU.

Unter Asahi Linux (Apple Silicon mit Linux) gibt es für PyTorch keine GPU – dort wird auf der
CPU mit allen Kernen trainiert. Mit OMR_DEVICE=cpu|cuda|mps lässt sich das Gerät erzwingen,
mit OMR_THREADS die Zahl der CPU-Threads.
"""
import os

import torch


def pick_device():
    want = os.environ.get("OMR_DEVICE")
    threads = int(os.environ.get("OMR_THREADS", "0")) or (os.cpu_count() or 2)
    torch.set_num_threads(threads)
    if want:
        return torch.device(want)
    if torch.cuda.is_available():
        return torch.device("cuda")
    if getattr(torch.backends, "mps", None) and torch.backends.mps.is_available():
        return torch.device("mps")
    return torch.device("cpu")
