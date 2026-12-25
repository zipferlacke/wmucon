// Bezeichnungen für Symboltypen, Symbolnamen, Text-Rollen und Takt-Status – Deutsch/Englisch.

import { getLang } from './i18n.js';

// [deutsch, englisch]
const KIND = {
  head: ['Notenkopf', 'Notehead'], 'head-chord': ['Akkord', 'Chord'], 'grace-chord': ['Vorschlag', 'Grace note'],
  stem: ['Notenhals', 'Stem'], flag: ['Fähnchen', 'Flag'], beam: ['Balken', 'Beam'],
  rest: ['Pause', 'Rest'], 'multiple-rest': ['Mehrtaktpause', 'Multi-measure rest'],
  alter: ['Versetzungszeichen', 'Accidental'], 'key-alter': ['Tonart-Vorzeichen', 'Key signature accidental'], key: ['Tonart', 'Key'],
  clef: ['Schlüssel', 'Clef'], 'time-pair': ['Taktart', 'Time signature'], 'time-whole': ['Taktart', 'Time signature'],
  barline: ['Taktstrich', 'Barline'], 'staff-barline': ['Taktstrich', 'Barline'], bracket: ['Eckige Klammer', 'Bracket'], brace: ['Geschweifte Klammer', 'Brace'],
  'augmentation-dot': ['Verlängerungspunkt', 'Augmentation dot'], articulation: ['Artikulation', 'Articulation'],
  dynamics: ['Dynamik', 'Dynamics'], slur: ['Bogen', 'Slur'],
  word: ['Wort', 'Word'], sentence: ['Text', 'Text'], 'lyric-item': ['Liedtext', 'Lyrics'], 'lyric-line': ['Liedtext', 'Lyrics'],
  'chord-name': ['Akkordsymbol', 'Chord symbol'], ledger: ['Hilfslinie', 'Ledger line'],
  unknown: ['Unbekanntes Zeichen', 'Unknown symbol'],
  'line-end': ['Zeilenstrich (Ende einer Liedzeile)', 'Line-end tick'], figure: ['Bezifferung', 'Figured bass'], bracket: ['Systemklammer', 'System bracket'], part: ['Teil eines erkannten Zeichens', 'Part of a recognised symbol'],
  sharp: ['Kreuz', 'Sharp'], flat: ['Be', 'Flat'], natural: ['Auflösungszeichen', 'Natural'],
  clef_g: ['Violinschlüssel', 'Treble clef'], clef_f: ['Bassschlüssel', 'Bass clef'], clef_c: ['C-Schlüssel', 'C clef'], OTTAVA: ['Oktavzeichen', 'Octave sign'], ottava: ['Oktavzeichen', 'Octave sign'],
  clef_8: ['Kleine 8 am Schlüssel', 'Small 8 at the clef'], tuplet: ['Triolenziffer', 'Tuplet number'],
};

const SHAPE = {
  NOTEHEAD_BLACK: ['Schwarzer Notenkopf', 'Black notehead'], NOTEHEAD_VOID: ['Halbe Note (hohl)', 'Half note (void)'],
  WHOLE_NOTE: ['Ganze Note', 'Whole note'], STEM: ['Notenhals', 'Stem'], LEDGER: ['Hilfslinie', 'Ledger line'],
  BEAM: ['Balken', 'Beam'], FLAG_1: ['Fähnchen (Achtel)', 'Flag (eighth)'], FLAG_2: ['Fähnchen (Sechzehntel)', 'Flag (16th)'],
  G_CLEF: ['Violinschlüssel', 'Treble clef'], F_CLEF: ['Bassschlüssel', 'Bass clef'], C_CLEF: ['C-Schlüssel', 'C clef'],
  FLAT: ['Be (♭)', 'Flat (♭)'], SHARP: ['Kreuz (♯)', 'Sharp (♯)'], NATURAL: ['Auflösungszeichen (♮)', 'Natural (♮)'],
  WHOLE_REST: ['Ganze Pause', 'Whole rest'], HALF_REST: ['Halbe Pause', 'Half rest'], QUARTER_REST: ['Viertelpause', 'Quarter rest'],
  EIGHTH_REST: ['Achtelpause', 'Eighth rest'], AUGMENTATION_DOT: ['Verlängerungspunkt', 'Augmentation dot'],
  THIN_BARLINE: ['Taktstrich', 'Barline'], BRACE: ['Geschweifte Klammer', 'Brace'], BRACKET: ['Eckige Klammer', 'Bracket'],
  TIME_SIGNATURE: ['Taktart', 'Time signature'], TEXT: ['Text', 'Text'],
  BREVE: ['Doppelganze (Brevis)', 'Breve'], TIE: ['Haltebogen', 'Tie'], SLUR: ['Bindebogen', 'Slur'],
  UNKNOWN: ['Unbekanntes Zeichen – bitte prüfen', 'Unknown symbol – please check'],
  DOUBLE_SHARP: ['Doppelkreuz', 'Double sharp'], DOUBLE_FLAT: ['Doppel-b', 'Double flat'],
  REST_WHOLE: ['Ganze Pause', 'Whole rest'], REST_HALF: ['Halbe Pause', 'Half rest'], REST_QUARTER: ['Viertelpause', 'Quarter rest'],
  REST_8: ['Achtelpause', 'Eighth rest'], REST_16: ['Sechzehntelpause', '16th rest'], REST_32: ['32stel-Pause', '32nd rest'],
  STACCATO: ['Staccato', 'Staccato'], STACCATISSIMO: ['Staccatissimo', 'Staccatissimo'], TENUTO: ['Tenuto', 'Tenuto'],
  ACCENT: ['Akzent', 'Accent'], MARCATO: ['Marcato', 'Marcato'], FERMATA: ['Fermate', 'Fermata'], TRILL: ['Triller', 'Trill'],
  MORDENT: ['Mordent', 'Mordent'], INVERTED_MORDENT: ['Pralltriller', 'Inverted mordent'], TURN: ['Doppelschlag', 'Turn'],
  BREATH: ['Atemzeichen', 'Breath mark'], SEGNO: ['Segno', 'Segno'], CODA: ['Coda', 'Coda'], TREMOLO: ['Tremolo', 'Tremolo'],
  DYN_PPP: ['Dynamik ppp', 'Dynamics ppp'], DYN_PP: ['Dynamik pp', 'Dynamics pp'], DYN_P: ['Dynamik p', 'Dynamics p'],
  DYN_MP: ['Dynamik mp', 'Dynamics mp'], DYN_MF: ['Dynamik mf', 'Dynamics mf'], DYN_F: ['Dynamik f', 'Dynamics f'],
  DYN_FF: ['Dynamik ff', 'Dynamics ff'], DYN_FFF: ['Dynamik fff', 'Dynamics fff'], DYN_SF: ['Dynamik sf', 'Dynamics sf'],
  DYN_SFZ: ['Dynamik sfz', 'Dynamics sfz'], DYN_FP: ['Dynamik fp', 'Dynamics fp'], DYN_RFZ: ['Dynamik rfz', 'Dynamics rfz'],
  DYN_SFP: ['Dynamik sfp', 'Dynamics sfp'],
};

const ROLE = {
  Title: ['Titel', 'Title'], Direction: ['Spielanweisung', 'Direction'], Dynamic: ['Dynamik', 'Dynamics'], Trill: ['Triller', 'Trill'], Lyrics: ['Liedtext', 'Lyrics'],
  Verse: ['Strophe', 'Verse'], Text: ['Text', 'Text'], ChordName: ['Akkord', 'Chord'],
};

const STATUS = {
  agree: ['Taktlänge passt zur Taktart', 'Measure length matches the time signature'],
  partial: ['teilweise passend oder unsichere Noten – kurz prüfen', 'partly matching or uncertain notes – please check'],
  differ: ['Taktlänge passt nicht – bitte in MuseScore prüfen', 'Measure length does not match – please check in MuseScore'],
  unconfirmed: ['nicht bestätigt', 'not confirmed'],
  unknown: ['keine Noten erkannt', 'no notes recognized'],
};

const CATEGORY = {
  notes: ['Noten', 'Notes'], stems: ['Hälse, Fähnchen & Balken', 'Stems, flags & beams'], rests: ['Pausen', 'Rests'],
  accidentals: ['Vorzeichen & Tonart', 'Accidentals & key'], clefs: ['Schlüssel', 'Clefs'], time: ['Taktart', 'Time signature'],
  barlines: ['Taktstriche & Klammern', 'Barlines & brackets'], dots: ['Punkte & Artikulation', 'Dots & articulation'],
  expression: ['Dynamik & Bögen', 'Dynamics & slurs'], text: ['Text & Liedtext', 'Text & lyrics'],
  ledgers: ['Hilfslinien', 'Ledger lines'], other: ['Sonstiges', 'Other'],
};

const pick = (pair) => (pair ? pair[getLang() === 'en' ? 1 : 0] : undefined);
const capitalize = (s) => s.charAt(0).toUpperCase() + s.slice(1);

/** Lesbarer Name für einen Symbolnamen wie `NOTEHEAD_BLACK`. */
export function shapeLabel(shape, kind) {
  if (!shape) return kindLabel(kind);
  const known = pick(SHAPE[shape]);
  if (known) return known;
  const en = getLang() === 'en';
  let m;
  if ((m = shape.match(/^FLAG_(\d)/))) return en ? `Flag ×${m[1]}` : `Fähnchen ×${m[1]}`;
  return capitalize(shape.replaceAll('_', ' ').toLowerCase());
}

export function kindLabel(kind) {
  return pick(KIND[kind]) ?? capitalize(String(kind ?? '').replaceAll('-', ' '));
}

/** Text-Rolle (Title, Lyrics, …) */
export function roleLabel(role) {
  if (!role) return null;
  return pick(ROLE[role]) ?? role;
}

export function statusLabel(status) {
  return pick(STATUS[status]) ?? status;
}

/** Kategorie aus dem Bericht ({id, label}) */
export function categoryLabel(cat) {
  if (!cat) return null;
  return pick(CATEGORY[cat.id]) ?? cat.label;
}
