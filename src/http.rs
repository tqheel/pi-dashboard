//! Shared HTTP helpers. Requests run on the GTK main loop, so no threads are needed.
use gtk::glib;
use soup::prelude::*;

pub fn session() -> soup::Session {
    soup::Session::builder()
        .timeout(15)
        .user_agent(concat!("pi-dashboard/", env!("CARGO_PKG_VERSION")))
        .build()
}

pub async fn get(session: &soup::Session, url: &str) -> Result<glib::Bytes, String> {
    let message = soup::Message::new("GET", url).map_err(|e| format!("{url}: {e}"))?;
    let body = session
        .send_and_read_future(&message, glib::Priority::DEFAULT)
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    match message.status() {
        soup::Status::Ok => Ok(body),
        status => Err(format!("{url}: {status:?}")),
    }
}

pub async fn get_json<T: serde::de::DeserializeOwned>(
    session: &soup::Session,
    url: &str,
) -> Result<T, String> {
    let body = get(session, url).await?;
    serde_json::from_slice(&body).map_err(|e| format!("{url}: {e}"))
}
