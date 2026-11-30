# WMucon – Notenerkennung, komplett in der App

PDF, Scan oder Handyfoto reinziehen → WMucon erkennt **Notenlinien, Noten, Rhythmus, Takte,
Schlüssel, Tonart, Vorzeichen, Pausen und Texte** und schreibt **MusicXML** für MuseScore.
Alles läuft in Rust im Prozess – **kein Java, kein Python, keine Zusatzprogramme**.

Erkanntes wird farbig über dem Original angezeigt, jeder Takt bekommt eine Ampel
(passt die Länge zur Taktart?). Wo die Erkennung danebenliegt: Bereich markieren (`R`)
und sagen, was dort ist – die Seite wird mit diesem Hinweis neu erkannt.

## Was erkannt wird

| | Verfahren |
|---|---|
| PDF / Bilder | hayro (reines Rust), PNG/JPG/TIFF/BMP/GIF/WebP, mehrseitig, Seiten parallel |
| Aufbereitung | Schatten ausgleichen, adaptive Binarisierung (Sauvola), Schräglage ±5°, Auflösung automatisch (Ziel ≈ 20 px Linienabstand) |
| Maßstab | Linienstärke + Linienabstand aus Lauflängen-Histogrammen (wie Audiveris' SCALE) |
| Notenlinien | Projektion in Streifen, 5er-Gruppen, Verkettung (gebogene Linien ok) |
| Linien entfernen | Notenlinien + Hilfslinien, Symbole darauf bleiben erhalten |
| Notenköpfe | gefüllt: Maxima der Distanztransformation + Formprüfung; hohl/ganz: eingeschlossene Weißflächen (durch Linien geteilte Löcher werden zusammengefügt) |
| Hälse, Taktstriche | senkrechte Striche; Taktstriche verbinden Notenzeilen zu Systemen (Klaviersystem) |
| Balken/Fähnchen, Punkte | Läufe am Halsende zählen; kleine runde Flecken rechts vom Kopf |
| Schlüssel | Violin-, Bass-, Altschlüssel aus Lage/Größe am Zeilenanfang |
| Tonart, Taktart | Vorzeichen nach dem Schlüssel; Taktart-Ziffern erkannt, Taktart aus den Taktlängen abgeleitet |
| Vorzeichen | Kreuz/Be/Auflöser über Loch-Lage und Ecken; gelten bis Taktende |
| Pausen | ganze, halbe, Viertel |
| Texte | ocrs (reines Rust, ONNX-Modelle), Rollen: Titel, Spielanweisung, Liedtext |
| Ausgabe | MusicXML 4.0 (partwise), eine Stimme pro Notenzeile, „In MuseScore öffnen“ |

### Trefferquote (gemessen)

`tools/gen_score.py` erzeugt Testseiten **mit Lösung** (Klaviersysteme, Tonarten, Akkorde,
Vorzeichen, punktierte Noten, Balken, Pausen, Hilfslinien). Gemessen auf 18 ungesehenen Seiten
(Tonhöhe **und** Dauer richtig, pro Ereignis):

| Variante | Trefferquote |
|---|---|
| Vektor-PDF | ~95 % |
| Scan (200 DPI, JPEG) | ~92 % |
| „Handyfoto“ (schief, Schatten, Rauschen, unscharf) | ~93 % |

Notenzeilen, Systeme, Schlüssel, Tonart, Taktart und Taktanzahl werden auf diesen Seiten
praktisch immer richtig erkannt. **Echte Noten sind vielfältiger** (andere Schriften, Bögen,
Mehrstimmigkeit, Triolen …) – dort wird die Quote niedriger liegen. Die Takt-Ampel zeigt, wo.

```bash
# eigene Messung
python3 tools/gen_score.py 42 seite && rsvg-convert -f pdf seite.svg -o seite.pdf
cargo run --release -p omr-engine --example eval -- seite.pdf seite.json
OMR_DIFF=1 cargo run --release -p omr-engine --example eval -- seite.pdf seite.json   # Fehler pro Takt
cargo run --release -p omr-engine --example debug -- seite.pdf overlay.png            # Erkanntes einzeichnen
```

### Noch nicht erkannt
Bögen/Haltebögen, Dynamik, Artikulation, Triolen, mehrere Stimmen in einer Zeile,
Sechzehntel-Balken in komplexen Gruppen, Wiederholungen/Volten, Handschrift.

## Texterkennung (Modelle)

Die zwei ocrs-Modelle (~10 MB) werden bei der ersten Erkennung automatisch nach
`<App-Daten>/models` geladen (Quelle in `src-tauri/src/models.rs`, weitere Spiegel – z. B. die
GitHub-Releases dieses Repos – dort eintragen). Ohne Internet läuft alles weiter, nur ohne Texte.
Abschaltbar in den Einstellungen.

## Entwickeln & bauen

```bash
git submodule add <repo-url>/wuefl-libs src/libs/wuefl-libs   # CSS + banner.js (sonst Fallback-Styles)
npm install
npm run dev            # tauri dev
npm run build          # Installer für das aktuelle OS
cargo test --workspace --release
```

Browser-Vorschau mit Beispieldaten: `python3 -m http.server -d src`.
`wmucon datei.pdf` öffnet eine Datei direkt.

## Aufbau

```
crates/omr-engine/   Erkennung (reines Rust)
  input.rs           PDF (hayro) / Bilder laden
  preprocess.rs      Hintergrund, Sauvola, Schräglage
  scale.rs           Linienstärke / Linienabstand
  staves.rs          Notenlinien
  page.rs            Seite komplett, automatische Auflösung, „Bereich prüfen“
  raster.rs          Linien entfernen, Distanztransformation, Komponenten
  symbols.rs         Köpfe, Hälse, Balken, Taktstriche, Schlüssel, Tonart, Vorzeichen, Pausen
  music.rs           Systeme, Takte, Akkorde, Tonhöhen, Dauern, Taktart, MusicXML
  ocr.rs             Texterkennung (ocrs) + Rollen
crates/omr-core/     Datenmodell, Bericht fürs Frontend, MusicXML-Leser
src-tauri/           Tauri-Backend: Durchlauf, Modelle, Export, MuseScore
src/                 Vanilla-JS-Frontend, nested CSS, wuefl-libs
tools/gen_score.py   Testseiten-Generator mit Lösung
```

Lizenz: AGPL-3.0-or-later.
