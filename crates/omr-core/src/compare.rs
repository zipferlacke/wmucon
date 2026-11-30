//! Vergleich zweier Erkennungen auf Taktebene.
//!
//! 1. [`measure_similarity`] bewertet zwei Takte (0 = nichts gemeinsam, 1 = identisch).
//! 2. [`align`] ordnet die Taktfolgen per Needleman-Wunsch einander zu, damit ein
//!    fehlender oder zusätzlicher Takt nicht alle folgenden Vergleiche verschiebt.

use crate::musicxml::{Measure, Token};

const ONSET_EPS: f64 = 1.0 / 96.0;

/// Ähnlichkeit zweier Takte (Dice-Koeffizient über gematchte Töne).
///
/// Ein Ton gilt als gleich, wenn Einsatz und Tonhöhe übereinstimmen.
/// Stimmt zusätzlich die Dauer, zählt er voll, sonst zu 75 %.
pub fn measure_similarity(a: &[Token], b: &[Token]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut used = vec![false; b.len()];
    let mut score = 0.0;
    for ta in a {
        let mut best: Option<(usize, f64)> = None;
        for (j, tb) in b.iter().enumerate() {
            if used[j] || ta.midi != tb.midi || (ta.onset - tb.onset).abs() > ONSET_EPS {
                continue;
            }
            let w = if (ta.dur - tb.dur).abs() <= ONSET_EPS { 1.0 } else { 0.75 };
            if best.map(|(_, bw)| w > bw).unwrap_or(true) {
                best = Some((j, w));
            }
        }
        if let Some((j, w)) = best {
            used[j] = true;
            score += w;
        }
    }
    2.0 * score / (a.len() + b.len()) as f64
}

/// Für jeden Takt aus `a`: zugeordneter Takt-Index in `b` und Ähnlichkeit.
/// `None` = homr hat an dieser Stelle keinen passenden Takt.
pub fn align(a: &[Measure], b: &[Measure]) -> Vec<Option<(usize, f64)>> {
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return Vec::new();
    }
    if m == 0 {
        return vec![None; n];
    }

    let sim: Vec<Vec<f64>> = a
        .iter()
        .map(|ma| b.iter().map(|mb| measure_similarity(&ma.tokens, &mb.tokens)).collect())
        .collect();

    // Lücken kosten etwas, damit schlechte Zuordnungen nicht „verschenkt“ werden.
    const GAP: f64 = -0.2;
    // Zuordnung lohnt erst ab einer Mindestähnlichkeit
    let pair = |i: usize, j: usize| sim[i][j] - 0.25;

    let mut dp = vec![vec![0.0f64; m + 1]; n + 1];
    for i in 1..=n {
        dp[i][0] = dp[i - 1][0] + GAP;
    }
    for j in 1..=m {
        dp[0][j] = dp[0][j - 1] + GAP;
    }
    for i in 1..=n {
        for j in 1..=m {
            let diag = dp[i - 1][j - 1] + pair(i - 1, j - 1);
            let up = dp[i - 1][j] + GAP;
            let left = dp[i][j - 1] + GAP;
            dp[i][j] = diag.max(up).max(left);
        }
    }

    let mut out = vec![None; n];
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        let cur = dp[i][j];
        if (cur - (dp[i - 1][j - 1] + pair(i - 1, j - 1))).abs() < 1e-9 {
            out[i - 1] = Some((j - 1, sim[i - 1][j - 1]));
            i -= 1;
            j -= 1;
        } else if (cur - (dp[i - 1][j] + GAP)).abs() < 1e-9 {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(onset: f64, midi: i32, dur: f64) -> Token {
        Token { onset, midi: Some(midi), dur }
    }
    fn m(tokens: Vec<Token>) -> Measure {
        Measure { tokens, ..Default::default() }
    }

    #[test]
    fn similarity() {
        let a = vec![t(0.0, 60, 1.0), t(1.0, 62, 1.0)];
        assert_eq!(measure_similarity(&a, &a), 1.0);
        let b = vec![t(0.0, 60, 1.0), t(1.0, 64, 1.0)];
        assert!((measure_similarity(&a, &b) - 0.5).abs() < 1e-9);
        let c = vec![t(0.0, 60, 2.0), t(1.0, 62, 1.0)];
        assert!((measure_similarity(&a, &c) - 0.875).abs() < 1e-9);
    }

    #[test]
    fn alignment_survives_missing_measure() {
        let ms: Vec<Measure> = (0..5).map(|k| m(vec![t(0.0, 60 + k, 4.0)])).collect();
        // homr hat Takt 2 verschluckt
        let homr: Vec<Measure> = ms.iter().enumerate().filter(|(k, _)| *k != 2).map(|(_, x)| x.clone()).collect();
        let al = align(&ms, &homr);
        assert_eq!(al[0], Some((0, 1.0)));
        assert_eq!(al[1], Some((1, 1.0)));
        assert_eq!(al[2], None);
        assert_eq!(al[3], Some((2, 1.0)));
        assert_eq!(al[4], Some((3, 1.0)));
    }
}
