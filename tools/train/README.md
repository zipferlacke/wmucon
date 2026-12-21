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

# Notenmodell trainieren

Das Modell `crates/omr-engine/models/notes.onnx` schaut sich jeden gefundenen Notenkopf mit
Umgebung an (7 × 16 Linienabstände) und beantwortet getrennt: Kopf (kein Kopf / gefüllt / halbe /
ganze / Doppelganze), Hals (keiner / oben / unten), Fähnchen bzw. Balken (0–3) und Punkte (0–2).
Daraus ergibt sich der Notenwert; die Engine übernimmt die Antworten, wo das Modell sicher ist.

```sh
# 1. Choräle als Klaviersatz (2 Stimmen je System) mit abgewandelten Rhythmen
python3 gen_piano.py pxml 110
# 2. rendern (wie oben)
python3 render.py pxml pseiten
# 3. Ausschnitte je Kopf (Antworten aus MuseScores SVG), 3 Verschlechterungen je Seite
python3 notes_crops.py pseiten labels.json noten_klavier.npz 3
python3 notes_crops.py seiten labels.json noten_sonst.npz 1
# 4. trainieren (auch weitertrainieren: letztes Argument = .pt)
python3 train_notes.py noten_klavier.npz,noten_sonst.npz notes.onnx 6
cp notes.onnx ../../crates/omr-engine/models/
```

# Erkennungsmodell (alle Zeichen einer Notenzeile auf einmal)

Statt einzelne Ausschnitte einzuordnen, sieht dieses Modell eine ganze Notenzeile und findet darin
selbst alle Zeichen mit Rahmen: Vorzeichen, Pausen, Notenköpfe, Fähnchen, Punkte, Artikulation,
Schlüssel, Taktzeichen, Dynamik … (Klassen wie `labels.json`). Ein von einer Linie zerteiltes ♯
ist für das Modell trotzdem ein ♯. Eigenes kleines Netz in der Art von CenterNet, keine fremde
Lizenz; Eingabe ein Streifen 128 px hoch (16 Linienabstände, 8 px je Linienabstand), beliebig breit.

Trainingsdaten: Stücke aus dem music21-Korpus, mit MuseScore gesetzt. Das Modell lernt nur aus
Bildern (PNG, verschlechtert wie Scan/Foto/Kopie); aus MuseScores SVG kommen nur die Lösungen
(welches Zeichen wo liegt).

**1. Daten erzeugen** – `det_data.py` (Stücke → MuseScore → Notenzeilen-Streifen). Alles schon
Vorhandene wird übersprungen, auch nach einem Abbruch mitten im Schritt; neue Seiten kommen dazu.

```sh
python3 det_data.py daten/stuecke --stuecke 300 --varianten 3
python3 det_data.py daten/klavier --klavier 200 --varianten 2
python3 det_data.py daten/alt --seiten schon_gerenderte_seiten --varianten 3
```

**2. Trainieren** – `train_det.py`, neu oder weiter. Beliebige Datenordner, mit `:gewicht` öfter
je Epoche (z. B. eigene Seiten zum Feintraining):

```sh
python3 train_det.py daten/stuecke,daten/klavier det.onnx 30            # neu
python3 train_det.py daten/stuecke,daten/klavier det.onnx 30 det.pt     # weiter, wo es aufgehört hat
python3 train_det.py daten/eigene:5,daten/stuecke det.onnx 34 det.pt    # gezielt nachtrainieren
```

Nach jeder Epoche wird `det.pt` geschrieben (Modell, Optimierer, Epoche) – damit lässt sich ein
Lauf auch auf einem anderen Rechner fortsetzen. Am Ende steht je Klasse, wie viele Zeichen auf
Stücken außerhalb des Trainings gefunden wurden (Genauigkeit = wie viele Funde stimmen,
Vollständigkeit = wie viele Zeichen gefunden wurden), und `det.onnx` + `det.json` werden exportiert.

**In die App übernehmen:** `det.onnx` und `det.json` nach `crates/omr-engine/models/` kopieren.
Abschalten zum Vergleich: `OMR_NO_DET=1`; Funde anzeigen: `OMR_DET=1`.

Der Trainingsstand des ausgelieferten Modells liegt in `det_arbeit/det.pt` – `sh det_all.sh`
trainiert von dort aus weiter. Er stammt aus 35 Durchläufen mit 55 Klassen und danach 8 Durchläufen
mit den Halsklassen (Lernrate `DET_LR=8e-4`); die Zahl der Durchläufe zählt ab dort (16 = 8 weitere).

**Halsklassen:** Hälse sind nach der Zahl ihrer Balken bzw. Fähnchen eingeteilt (`stem`,
`stem_b1` … `stem_b3`) – so sagt das Modell direkt den Notenwert, auch bei übereinanderliegenden
Balken und Balkenstummeln. `det_halsklassen.py alt neu` macht das aus einem Datenordner von
`det_data.py` (ohne neu zu rendern). `train_det.py` übernimmt ein `det.pt` mit weniger Klassen als
Start; die neuen Klassen beginnen wie ihre Grundklasse.

**Alles in einem** – `det_all.sh` erzeugt beide Datensätze (Fertiges übersprungen) und trainiert;
liegt im Arbeitsordner schon ein `det.pt`, geht es dort weiter:

```sh
sh det_all.sh det_arbeit 16
```

## Auf eine eigene Notenausgabe nachtrainieren

Gedruckte Ausgaben sehen verschieden aus (Kopfform, Balkendicke, Papier). Mit einer von Hand
geprüften Seite lässt sich das Modell darauf einstellen – im ausgelieferten Modell steckt so eine
Gesangbuch-Seite (Systeme 1–2 geübt, System 3 nur geprüft: dort danach keine falschen Takte mehr).

```sh
# koepfe.json: [{"x", "y", "il", "head", "stem", "flags", "dots"}, …] in Pixeln der Seite
python3 page_crops.py seite.png koepfe.json seite.npz 24
OMR_LR=6e-4 python3 train_notes.py seite.npz,seite.npz,teil_klavier.npz,teil_sonst.npz notes.onnx 2 notes.pt
```

## Mac (Apple Silicon) und Asahi Linux

* **Gerät:** `train.py`, `train_notes.py` und `train_det.py` nehmen automatisch die NVIDIA-GPU (CUDA), unter macOS
  die Apple-GPU (MPS), sonst die CPU mit allen Kernen. Erzwingen mit `OMR_DEVICE=cpu|mps|cuda`,
  Threads mit `OMR_THREADS=8`. Unter **Asahi Linux** gibt es für PyTorch keine GPU – dort läuft
  das Training auf der CPU (M1 Pro: 8 Leistungskerne, deutlich schneller als hier im Container).
* **Speicher:** 16 GB reichen; die Ausschnitte liegen komplett im Speicher (≈ 1,5 GB für 380 000
  Ausschnitte). Bei Bedarf weniger Varianten je Seite erzeugen.
* **MuseScore:** `render.py` sucht `mscore3`/`mscore`/`musescore`, unter macOS
  `/Applications/MuseScore 3.app`, sonst Flatpak (`org.musescore.MuseScore`, auch auf Asahi für
  aarch64 verfügbar). Eigener Pfad: `OMR_MSCORE="/pfad/zu/mscore"`. Getestet ist MuseScore 3;
  MuseScore 4 schreibt das SVG ähnlich, die Maße (360 SVG-Einheiten je Zoll) bitte prüfen.
* **Pakete:** `pip install torch onnx music21 svgelements opencv-python pillow numpy`
  (unter Asahi: `python3 -m venv` empfohlen; Torch gibt es für aarch64 als CPU-Version).
