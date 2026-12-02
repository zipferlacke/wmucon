# Zeichen-Klassifikator trainieren

Das Modell `crates/omr-engine/models/glyphs.onnx` erkennt, was an einer Stelle steht:
Vorzeichen (auch Doppelkreuz/-b), Pausen, Fähnchen, Notenköpfe, Punkte, Artikulation
(Staccato, Tenuto, Akzent, Marcato …), Verzierungen (Triller, Mordent, Doppelschlag),
Fermaten, Atemzeichen, Dynamik (ppp … fff, sf, sfz, fp, rfz, sfp), Schlüssel, Taktzeichen,
Segno/Coda und Tremolo – Klassen siehe `labels.json`.

Benötigt: MuseScore 3 (`mscore3`), Python mit `music21`, `svgelements`, `opencv-python`,
`torch`, `onnx`.

```sh
# 1. Stücke (music21-Korpus) zufällig mit Notation anreichern
python3 gen_pieces.py xml 140
# 2. mit MuseScore rendern; Zeichenpositionen aus dem SVG-Export
python3 render.py xml seiten
# 3. (neue Zeichenformen benennen: Kontaktbogen ansehen, labels.json ergänzen)
python3 sheet.py seiten bogen.png Accidental,Rest,Hook
# 4. Ausschnitte mit Scan-/Foto-Verschlechterung
python3 crops.py seiten labels.json ausschnitte.npz 3
# 5. trainieren und exportieren
python3 train.py ausschnitte.npz glyphs.onnx 7
cp glyphs.onnx ../../crates/omr-engine/models/
```

Prüfen am Ende des Laufs: Genauigkeit je Klasse auf Stücken, die nicht im Training waren.
`notation_eval.py vorlage.musicxml erkannt.musicxml …` zählt die Zeichen in der Ausgabe.
