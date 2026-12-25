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
| Notenköpfe | Formsuche (Distanztransformation, eingeschlossene Weißflächen, Ellipsen-Ring am Halsende), Lage und Art vom **Erkennungsmodell** (alle Zeichen einer Notenzeile auf einmal) und **Notenmodell** (je Kopf: gefüllt/hohl, Hals, Balken, Punkte) bestätigt; beide eigene kleine Netze über rten, auch im Browser |
| Hälse, Taktstriche | senkrechte Striche; Taktstriche verbinden Notenzeilen zu Systemen (Klaviersystem); auch Mensurstriche (nur zwischen den Zeilen, vom Liedtext unterbrochen) |
| Balken/Fähnchen, Punkte | Läufe am Halsende zählen (Achtel, Sechzehntel, 32tel; abgerissene Fähnchen in Scans); kleine runde Flecken rechts vom Kopf |
| Wiederholungen & Sprünge | Wiederholungsstriche mit Punkten, Volten (1./2. Klammer), Segno, Coda, Faulenzer (Takt wiederholen); Texte D.C./D.S./Fine/To Coda über die Texterkennung |
| Mehrstimmigkeit | zwei Stimmen pro Zeile (Hälse oben/unten, z. B. Chorsatz auf zwei Systemen) |
| Schlüssel | Violin-, Bass-, Altschlüssel aus Lage/Größe am Zeilenanfang |
| Tonart, Taktart | Vorzeichen nach dem Schlüssel; Taktart-Ziffern erkannt, Taktart aus den Taktlängen abgeleitet |
| Vorzeichen | Kreuz/Be/Auflöser über Loch-Lage und Ecken; gelten bis Taktende |
| Pausen | ganze, halbe, Viertel, Achtel, Sechzehntel, 32tel |
| Texte | PaddleOCR-Modelle über rten (reines Rust); Rollen: Titel, Komponist, Spielanweisung, Liedtext, Strophenblock, Sprungtexte |
| Ausgabe | MusicXML 4.0 (partwise) mit Seitenlayout, Wiederholungen/Volten/Sprüngen, zwei Stimmen pro Zeile, „In MuseScore öffnen“ |

### Trefferquote (gemessen)

`tools/gen_score.py` erzeugt Testseiten **mit Lösung** (Klaviersysteme, Chorsätze, Tonarten,
Akkorde, Vorzeichen, punktierte Noten, Sechzehntel mit Fähnchen und Balken, kurze Pausen,
Wiederholungen, Volten, Segno/Coda, D.C./D.S., Faulenzer, Liedtext in 4 Sprachen).
`tools/make_evalset.sh` macht daraus PDF, Scan und Foto und misst. Stand Dezember 2026, 8 ungesehene
Seiten (Tonhöhe **und** Dauer richtig, pro Note/Pause):

| Variante | gesamt | Sechzehntel | Achtel |
|---|---|---|---|
| Vektor-PDF | 98 % | 99 % | 98 % |
| Scan (150 DPI, JPEG) | 94 % | 89 % | 98 % |
| „Handyfoto“ (perspektivisch, ungleiches Licht, unscharf) | 81 % | 75 % | 78 % |

Wiederholungen/Volten/Segno/Coda/Sprungtexte (PDF, mit Texterkennung): 30 von 31 richtig, keine
Fehlalarme. **Echte Noten sind vielfältiger** (alte Drucke, Bögen, Triolen …) – dort liegt die
Quote niedriger. Die Takt-Ampel zeigt, wo nachzusehen ist.

```bash
# eigene Messung
python3 tools/gen_score.py 42 seite && rsvg-convert -f pdf seite.svg -o seite.pdf
cargo run --release -p omr-engine --example eval -- seite.pdf seite.json
OMR_DIFF=1 cargo run --release -p omr-engine --example eval -- seite.pdf seite.json   # Fehler pro Takt
cargo run --release -p omr-engine --example debug -- seite.pdf overlay.png            # Erkanntes einzeichnen
```

### Noch nicht erkannt
Bögen/Haltebögen, Dynamik, Artikulation, Triolen, mehr als zwei Stimmen pro Zeile, Generalbass-
Ziffern, Handschrift. Gelesene Taktangaben (Ziffern) fließen noch nicht ein – die Taktart wird aus
den Taktlängen bestimmt (6/8 und 3/4 sind so nicht unterscheidbar).

## Selbst korrigieren

„Bereich prüfen“ (Taste R): Rechteck um eine Stelle ziehen und sagen, was dort ist – Note
(gefüllt/hohl, Tonhöhe ergibt sich aus der Lage), ♭/♯/♮ für die Note rechts daneben, Pause (ganze
bis Sechzehntel), Taktstrich, „hier ist nichts“ (Erkanntes löschen) oder „hier ist eine
Notenzeile“. Die Korrekturen bleiben bei jeder neuen Berechnung der Seite erhalten; Takte und
MusicXML werden sofort neu gerechnet.

## Browser-Version

Dieselbe Oberfläche wie die App, die Erkennung läuft als WebAssembly im Browser (nichts verlässt
den Rechner): `tools/build-web.sh` baut `wmucon-web.zip` (Oberfläche, WebAssembly, Modelle für die
Texterkennung, `.htaccess`). Auf einen Webspace entpacken – fertig. Unterschiede zur App: MuseScore
kann nicht direkt gestartet werden (die MusicXML-Datei wird heruntergeladen), kein Arbeitsordner.

## Texterkennung (Modelle)

Die PaddleOCR-Modelle (~31 MB, für Kyrillisch +~8 MB) werden bei der ersten Erkennung automatisch nach
`<App-Daten>/models` geladen (Quelle in `src-tauri/src/models.rs`, weitere Spiegel – z. B. die
GitHub-Releases dieses Repos – dort eintragen). Ohne Internet läuft alles weiter, nur ohne Texte.
Abschaltbar in den Einstellungen.

## Entwickeln & bauen

```bash
tools/fetch-wuefl-libs.sh   # neuestes Release von wuefl-libs nach src/libs/wuefl-libs (sonst Fallback-Styles)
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
  ocr.rs             Texterkennung (PaddleOCR über rten) + Rollen
  nav.rs             Wiederholungen, Volten, Segno/Coda, Sprungtexte
  session.rs         gemeinsamer Ablauf für App und Browser (Bericht, Bereich prüfen, MusicXML)
crates/omr-core/     Datenmodell, Bericht fürs Frontend, MusicXML-Leser
src-tauri/           Tauri-Backend: Durchlauf, Modelle, Export, MuseScore
src/                 Vanilla-JS-Frontend, nested CSS, wuefl-libs
tools/gen_score.py   Testseiten-Generator mit Lösung
```

Lizenz: AGPL-3.0-or-later.

Die eigenen Modelle sind unter anderem mit gescannten Drucken aus dem Datensatz
[OLiMPiC](https://github.com/ufal/olimpic-icdar24) (Mayer, Straka, Hajič jr., Pecina; CC BY-SA 4.0) und [OSSQ-OMR](https://github.com/MALerLab/ossq-omr) (Streichquartette; Lösungen CC0,
Scans gemeinfreier Drucke von IMSLP) nachtrainiert, dazu mit Seiten, die aus Stücken des Datensatzes
[PDMX](https://zenodo.org/records/15571083) (Long, Novack, Berg-Kirkpatrick, McAuley; CC BY 4.0) gesetzt wurden.
