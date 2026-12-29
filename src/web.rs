//! Web tile: any URL in a WebKitGTK view.
use gtk::{glib, prelude::*};
use webkit::prelude::*;

pub fn new(url: &str, refresh_minutes: u32, allow_location: bool, zoom: f64) -> webkit::WebView {
    let view = webkit::WebView::new();
    view.set_zoom_level(zoom);
    // Everything a page asks for is refused, except location when the tile opts in.
    view.connect_permission_request(move |_, request| {
        if allow_location && request.is::<webkit::GeolocationPermissionRequest>() {
            request.allow();
        } else {
            request.deny();
        }
        true
    });
    view.load_uri(url);

    if refresh_minutes > 0 {
        let weak = view.downgrade();
        glib::timeout_add_seconds_local(refresh_minutes.saturating_mul(60), move || {
            let Some(view) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            view.reload();
            glib::ControlFlow::Continue
        });
    }
    view
}
