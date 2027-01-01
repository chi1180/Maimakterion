use super::*;

pub(crate) fn register(context: &WebContext) {
        if let Some(manager) = context.security_manager() {
            manager.register_uri_scheme_as_secure(SCHEME);
            manager.register_uri_scheme_as_local(SCHEME);
            manager.register_uri_scheme_as_cors_enabled(SCHEME);
        }

        context.register_uri_scheme(SCHEME, |request| {
            let uri = request.uri().map(|uri| uri.to_string()).unwrap_or_default();
            let path = uri
                .strip_prefix("app://")
                .and_then(|rest| rest.strip_prefix(HOST))
                .unwrap_or(&uri)
                .split(['?', '#'])
                .next()
                .filter(|path| !path.is_empty())
                .unwrap_or("/index.html");

            // Conversation attachments are served from disk, never the network.
            // The path is `<id>/<file>`; store::attachment_path rejects any
            // traversal or unexpected characters.
            if let Some(rest) = path.strip_prefix("/attachment/") {
                let mut served = false;
                if let Some((id, name)) = rest.split_once('/') {
                    if let Some(file) = crate::store::attachment_path(id, name) {
                        if let Ok(bytes) = std::fs::read(&file) {
                            let length = bytes.len() as i64;
                            let stream =
                                gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
                            request.finish(
                                &stream,
                                length,
                                Some(crate::store::attachment_mime(name)),
                            );
                            served = true;
                        }
                    }
                }
                if !served {
                    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(b""));
                    request.finish(&stream, 0, Some("text/plain; charset=utf-8"));
                }
                return;
            }

            match crate::assets::lookup(path) {
                Some(asset) => {
                    let bytes = glib::Bytes::from_static(asset.bytes);
                    let stream = gio::MemoryInputStream::from_bytes(&bytes);
                    request.finish(&stream, asset.bytes.len() as i64, Some(asset.mime));
                }
                None => {
                    eprintln!("renderer: missing asset {path}");
                    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(b""));
                    request.finish(&stream, 0, Some("text/plain; charset=utf-8"));
                }
            }
        });
}
