//! Eingabe laden: PDF-Seiten (gerendert mit hayro, reines Rust) oder Bilder.
//! PDF-Seiten werden erst bei Bedarf gerendert, damit sie bei Bedarf mit
//! höherer Auflösung neu gerendert werden können.

use crate::{Error, Result};
use image::GrayImage;
use std::path::Path;
use std::sync::Arc;

/// Eine Seite, die (ggf. in verschiedenen Auflösungen) gerendert werden kann.
#[derive(Clone)]
pub enum PageSource {
    Image(Arc<GrayImage>),
    Pdf { bytes: Arc<Vec<u8>>, index: usize },
}

impl PageSource {
    pub fn is_pdf(&self) -> bool {
        matches!(self, PageSource::Pdf { .. })
    }

    /// Rendert die Seite. `dpi` gilt nur für PDFs; Bilder werden um `scale` vergrößert.
    pub fn render(&self, dpi: f32, scale: f32) -> Result<GrayImage> {
        match self {
            PageSource::Image(img) => {
                if (scale - 1.0).abs() < 0.01 {
                    Ok((**img).clone())
                } else {
                    let w = (img.width() as f32 * scale).round().max(1.0) as u32;
                    let h = (img.height() as f32 * scale).round().max(1.0) as u32;
                    Ok(image::imageops::resize(&**img, w, h, image::imageops::FilterType::Lanczos3))
                }
            }
            PageSource::Pdf { bytes, index } => render_pdf_page(bytes, *index, dpi),
        }
    }
}

pub fn load(path: &Path) -> Result<Vec<PageSource>> {
    let bytes = std::fs::read(path)?;
    load_bytes(bytes)
}

pub fn load_bytes(bytes: Vec<u8>) -> Result<Vec<PageSource>> {
    if bytes.starts_with(b"%PDF") || bytes.windows(5).take(1024).any(|w| w == b"%PDF-") {
        let bytes = Arc::new(bytes);
        let pdf = hayro::hayro_syntax::Pdf::new(bytes.to_vec())
            .map_err(|e| Error::Pdf(format!("{e:?}")))?;
        let n = pdf.pages().len();
        if n == 0 {
            return Err(Error::Pdf("Das PDF enthält keine Seiten.".into()));
        }
        Ok((0..n).map(|index| PageSource::Pdf { bytes: bytes.clone(), index }).collect())
    } else {
        let img = image::load_from_memory(&bytes)?;
        Ok(vec![PageSource::Image(Arc::new(flatten_alpha(img)))])
    }
}

/// Helligkeit eines Pixels; kräftig bunte Striche (Buntstift, Textmarker, farbige Anmerkungen)
/// zählen als Papier, denn Noten sind schwarz/grau gedruckt.
pub fn ink_lum(r: u8, g: u8, b: u8) -> f32 {
    let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
    let (mx, mn) = (r.max(g).max(b) as f32, r.min(g).min(b) as f32);
    let chroma = mx - mn;
    // 0 bei unbunt, 1 bei deutlich bunt
    let t = ((chroma - 45.0) / 35.0).clamp(0.0, 1.0);
    lum + (255.0 - lum) * t
}

/// Transparente Bereiche (PNG) als Weiß behandeln, dann in Graustufen.
fn flatten_alpha(img: image::DynamicImage) -> GrayImage {
    let rgba = img.to_rgba8();
    let mut out = GrayImage::new(rgba.width(), rgba.height());
    for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
        let [r, g, b, a] = p.0;
        let lum = ink_lum(r, g, b);
        let a = a as f32 / 255.0;
        o.0[0] = (lum * a + 255.0 * (1.0 - a)).round() as u8;
    }
    out
}

fn render_pdf_page(bytes: &[u8], index: usize, dpi: f32) -> Result<GrayImage> {
    use hayro::hayro_interpret::InterpreterSettings;
    let pdf = hayro::hayro_syntax::Pdf::new(bytes.to_vec()).map_err(|e| Error::Pdf(format!("{e:?}")))?;
    let pixmaps = hayro::render_pdf(
        &pdf,
        dpi / 72.0,
        InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        Some(index..=index),
    )
    .ok_or_else(|| Error::Pdf("Seite konnte nicht gerendert werden".into()))?;
    let pm = pixmaps
        .into_iter()
        .next()
        .ok_or_else(|| Error::Pdf(format!("Seite {} fehlt", index + 1)))?;
    let (w, h) = (pm.width() as u32, pm.height() as u32);
    let data = pm.data_as_u8_slice();
    // vormultipliziertes RGBA auf weißem Hintergrund → Graustufen
    let mut out = GrayImage::new(w, h);
    for (o, px) in out.pixels_mut().zip(data.chunks_exact(4)) {
        let a = px[3] as f32 / 255.0;
        // vormultipliziert: Farbe zurückrechnen, damit die Buntheit stimmt
        let un = |c: u8| if a > 0.0 { (c as f32 / a).min(255.0) as u8 } else { 255 };
        let lum = ink_lum(un(px[0]), un(px[1]), un(px[2])) * a;
        o.0[0] = (lum + 255.0 * (1.0 - a)).clamp(0.0, 255.0) as u8;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::ink_lum;
    #[test]
    fn buntstift_wird_papier() {
        assert!(ink_lum(20, 20, 25) < 40.0); // schwarze Tinte
        assert!(ink_lum(120, 118, 125) < 130.0); // grauer Scan
        assert!(ink_lum(200, 40, 40) > 250.0); // roter Buntstift
        assert!(ink_lum(40, 60, 200) > 250.0); // blau
        assert!(ink_lum(245, 235, 200) > 230.0); // vergilbtes Papier
    }
}
