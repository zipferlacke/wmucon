# Arbeitsordner Erkennungsmodell

* `det.pt` – Trainingsstand (Modell, Optimierer, Epoche) des ausgelieferten Modells:
  20 Epochen auf 21 600 Notenzeilen (967 MuseScore-Seiten, je 2–3 Verschlechterungen).
  `sh det_all.sh det_arbeit 30` trainiert von hier aus weiter (die Daten werden dafür neu erzeugt,
  Fertiges übersprungen); `train_det.py … 30 det_arbeit/det.pt` ebenso.
* Nach einem Training liegen hier auch `det.onnx` und `det.json`. Für die App nach
  `crates/omr-engine/models/` kopieren (dort liegt die ausgelieferte Fassung).

Ergebnis des ausgelieferten Modells auf Stücken außerhalb des Trainings: Genauigkeit 98,3 %,
Vollständigkeit 98,8 % (Vorzeichen 99,4–99,8 %, Pausen 100 %, Köpfe 97,8–99,6 %, Hälse 97,2 %).
In der App (Testsätze Tonhöhe + Dauer): PDF 98,4 → 99,1 %, Scan 96,7 → 97,2 %, Foto 87,7 → 88,5 %.
