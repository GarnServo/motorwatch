use std::sync::LazyLock;

pub(super) struct Asset {
    path: &'static str,
    pub mime: &'static str,
    pub body: &'static str,
    pub compressed: Vec<u8>,
    pub etag: String,
}

pub(super) struct Site {
    pub html: String,
    prefix: String,
    files: Vec<Asset>,
}

impl Site {
    pub fn lookup(&self, url: &str) -> Option<(&Asset, bool)> {
        let path = url.split('?').next()?;
        let versioned = path.strip_prefix(&self.prefix);
        let name = versioned.unwrap_or(path);
        let file = self.files.iter().find(|file| file.path == name)?;
        Some((file, versioned.is_some()))
    }
}

// Relative imports inherit the entry point's version directory. Changing a
// dependency therefore invalidates the entire graph without a JS build step.
pub(super) static SITE: LazyLock<Site> = LazyLock::new(|| {
    macro_rules! sources {
        ($($path:literal),+) => { [ $((concat!("/", $path), include_str!($path))),+ ] };
    }
    let sources = sources!(
        "app.js",
        "app.css",
        "ui/state.js",
        "ui/api.js",
        "ui/view.js",
        "ui/alerts.js",
        "ui/dialogs.js",
        "ui/description.js",
        "ui/gallery.js",
        "ui/filters.js",
        "ui/jobs.js",
        "ui/listings.js",
        "ui/markets.js",
        "ui/navigation.js",
        "ui/settings.js",
        "ui/shortcuts.js",
        "ui/watches.js",
        "ui/places.js",
        "ui/activity.js",
        "ui/live.js",
        "ui/ai.js"
    );
    let prefix = format!("/assets/{:x}", super::browse::fingerprint(sources));
    let hints: String = sources
        .iter()
        .filter(|(path, _)| {
            path.starts_with("/ui/") && !matches!(*path, "/ui/ai.js" | "/ui/gallery.js")
        })
        .map(|(path, _)| format!(r#"<link rel="modulepreload" href="{prefix}{path}">"#))
        .collect();
    let files = sources
        .into_iter()
        .map(|(path, body)| Asset {
            path,
            body,
            mime: if path.ends_with(".css") {
                "text/css"
            } else {
                "text/javascript"
            },
            compressed: super::gzip(body.as_bytes()).unwrap(),
            etag: format!("W/\"{:x}\"", super::browse::fingerprint(body)),
        })
        .collect();
    let html = include_str!("index.html")
        .replace("</head>", &format!("{hints}</head>"))
        .replace("/app.js", &format!("{prefix}/app.js"))
        .replace("/app.css", &format!("{prefix}/app.css"));
    Site {
        html,
        prefix,
        files,
    }
});

#[test]
fn module_graph_revalidates_only_unversioned_assets() {
    for file in &SITE.files {
        let path = format!("{}{}", SITE.prefix, file.path);
        assert!(SITE.lookup(&path).unwrap().1);
        assert!(!SITE.lookup(file.path).unwrap().1);
        assert!(
            SITE.lookup(&format!("/assets/stale{}", file.path))
                .is_none()
        );
        assert!(!file.compressed.is_empty());
    }
}
