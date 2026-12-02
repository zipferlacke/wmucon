//! Trackpad-Pinch unter Linux: WebKitGTK würde sonst die ganze Oberfläche vergrößern (und lässt
//! sich nicht wieder verkleinern). Die Geste wird hier abgefangen und als Zoom an die
//! Notenansicht weitergegeben (`window.wmuconPinch(faktor, x, y)` im Frontend).

use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use tauri::WebviewWindow;

pub fn install(window: &WebviewWindow) {
    let win = window.clone();
    let _ = window.with_webview(move |wv| {
        let view = wv.inner();
        let gesture = gtk::GestureZoom::new(&view);
        gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
        let last = Rc::new(Cell::new(1.0f64));
        {
            let last = last.clone();
            gesture.connect_begin(move |g, _| {
                last.set(1.0);
                g.set_state(gtk::EventSequenceState::Claimed);
            });
        }
        gesture.connect_scale_changed(move |g, scale| {
            let f = scale / last.get();
            last.set(scale);
            let (x, y) = g.bounding_box_center().unwrap_or((-1.0, -1.0));
            let _ = win.eval(format!("window.wmuconPinch && window.wmuconPinch({f}, {x}, {y})"));
        });
        // Die Geste lebt so lange wie die Ansicht
        unsafe {
            view.set_data("wmucon-pinch", gesture);
        }
    });
}
