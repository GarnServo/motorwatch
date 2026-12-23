use lettre::message::{Attachment, MultiPart, SinglePart};

use crate::alert::{self, Alert, money};

// Gmail cuts a message off after 102 KB. Later vehicles take one line each.
const ROWS: usize = 40;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn linked(a: &Alert, inner: &str) -> String {
    match a.link() {
        Some(url) => format!(
            r#"<a href="{}" style="color:inherit;text-decoration:none">{inner}</a>"#,
            escape(url)
        ),
        None => inner.to_owned(),
    }
}
fn pill(class: &str, colours: &str, text: &str) -> String {
    format!(
        r#"<span class="{class}" style="display:inline-block;margin:3px 6px 3px 0;padding:3px 10px;line-height:1.5;vertical-align:middle;border-radius:999px;font-size:13px;font-weight:500;white-space:nowrap;{colours}">{text}</span>"#
    )
}
fn pills(a: &Alert) -> String {
    let mut pills = String::new();
    if a.is_deal() {
        let below = format!("{} below", money(a.saving()));
        pills += &pill("tint", "color:#ae380e;background:#fff3eb", &below);
    }
    if let Some(n) = a.dropped {
        let down = format!("Down {}", money(n));
        pills += &pill("plain", "color:#57534d;background:#efeeed", &down);
    }
    pills
}

fn single(a: &Alert) -> String {
    let label = match (a.simulated, a.is_deal()) {
        (true, _) => "Test. This vehicle is made up.",
        (_, true) => "Deal",
        _ => "New vehicle",
    };
    let mut html = format!(
        r#"<p class="muted" style="margin:0 0 6px;color:#69635d;font-size:13px">{label}</p>
<h1 class="ink" style="margin:0;color:#1c1917;font-size:26px;line-height:1.2;font-weight:500;letter-spacing:-.7px">{}</h1>
<p class="body" style="margin:6px 0 18px;color:#57534d;font-size:15px;line-height:1.5">{}</p>
<p class="ink" style="margin:0;color:#1c1917;font-size:32px;line-height:1.1;font-weight:500;letter-spacing:-1px">{}</p>
<div>{}</div>"#,
        linked(a, &escape(&a.title)),
        escape(&a.specs()),
        money(a.price),
        pills(a)
    );
    let under = a.bargain().map(|w| {
        format!(
            "{:.1}% under its {} estimate from {} similar vehicles.",
            a.discount(),
            money(w.estimate),
            w.similar
        )
    });
    let range = a.range().map(|range| format!("{range}."));
    let lines = [under, range, a.caution().map(str::to_owned)];
    for (i, line) in lines.into_iter().flatten().enumerate() {
        let gap = if i == 0 { 12 } else { 2 };
        html += &format!(
            r#"<p class="body" style="margin:{gap}px 0 0;color:#57534d;font-size:14px;line-height:1.5">{line}</p>"#
        );
    }
    if let Some(url) = a.link() {
        html += &format!(
            r#"<p style="margin:22px 0 0"><a class="cta" href="{}" style="display:inline-block;background:#1c1917;color:#ffffff;border-radius:999px;padding:12px 22px;font-size:15px;font-weight:500;text-decoration:none">View on Trade Me</a></p>"#,
            escape(url)
        );
    }
    // Below the facts, because the only large photo is a square.
    if let Some(url) = a.image(true) {
        let photo = format!(
            r#"<img src="{url}" width="542" alt="" style="display:block;width:100%;height:auto;border-radius:12px;margin-top:24px">"#
        );
        html += &linked(a, &photo);
    }
    html
}

fn row(a: &Alert) -> String {
    let photo = match a.image(false) {
        Some(url) => format!(
            r#"<img src="{url}" width="128" height="96" alt="" style="display:block;border-radius:10px">"#
        ),
        None => {
            r#"<div class="wash" style="height:72px;background:#efeeed;border-radius:10px"></div>"#
                .into()
        }
    };
    let range = a.caution().map(str::to_owned).or(a.range()).map_or(String::new(), |text| {
        format!(
            r#"<div class="muted" style="margin-top:6px;color:#69635d;font-size:13px">{text}</div>"#
        )
    });
    format!(
        r#"<table role="presentation" class="line" width="100%" cellspacing="0" cellpadding="0" style="border-top:1px solid #e6e4e1"><tr>
<td class="thumb" width="128" valign="top" style="width:128px;padding:16px 16px 16px 0">{}</td>
<td valign="top" style="padding:16px 0"><div class="ink" style="color:#1c1917;font-size:16px;line-height:1.35;font-weight:500;letter-spacing:-.2px">{}</div>
<div class="muted" style="margin:2px 0 8px;color:#69635d;font-size:13px;line-height:1.5">{}</div>
<div class="ink" style="color:#1c1917;font-size:19px;line-height:1.3;font-weight:500"><span style="margin-right:10px;letter-spacing:-.4px">{}</span>{}</div>{range}</td></tr></table>
"#,
        linked(a, &photo),
        linked(a, &escape(&a.title)),
        escape(&a.specs()),
        money(a.price),
        pills(a)
    )
}
fn line(a: &Alert) -> String {
    let below = if a.is_deal() {
        format!(" · {} below", money(a.saving()))
    } else {
        String::new()
    };
    let title = linked(a, &escape(&a.title));
    format!("<br>{title} · {}{below}\n", money(a.price))
}

fn digest(alerts: &[&Alert]) -> String {
    let (rows, lines) = alerts.split_at(alerts.len().min(ROWS));
    let mut html = format!(
        r#"<h1 class="ink" style="margin:0 0 20px;color:#1c1917;font-size:26px;line-height:1.2;font-weight:500;letter-spacing:-.7px">{}</h1>
"#,
        alert::headline(alerts)
    );
    rows.iter().for_each(|a| html += &row(a));
    if !lines.is_empty() {
        html += &format!(
            r#"<div class="line body" style="border-top:1px solid #e6e4e1;padding-top:16px;color:#57534d;font-size:14px;line-height:1.9">{} more"#,
            lines.len()
        );
        lines.iter().for_each(|a| html += &line(a));
        html += "</div>";
    }
    html
}

fn render(subject: &str, alerts: &[&Alert]) -> String {
    format!(
        include_str!("email.html"),
        subject = escape(subject),
        preview = escape(&alert::summary(alerts)),
        content = match alerts {
            [one] => single(one),
            _ => digest(alerts),
        },
        footer = alert::found_by(alerts)
            .map(|text| escape(&text) + ".<br>")
            .unwrap_or_default(),
    )
}

pub fn parts(subject: &str, alerts: &[&Alert]) -> MultiPart {
    // Mail apps draw no SVG, so the logo travels along as a small picture.
    let mark = Attachment::new_inline("mark".into()).body(
        include_bytes!("mark.png").to_vec(),
        "image/png".parse().unwrap(),
    );
    MultiPart::alternative()
        .singlepart(SinglePart::plain(alert::plain(alerts)))
        .multipart(
            MultiPart::related()
                .singlepart(SinglePart::html(render(subject, alerts)))
                .singlepart(mark),
        )
}

#[test]
fn one_vehicle_shows_its_facts_and_a_test_says_so() {
    let mut alert = Alert::sample();
    alert.title = "<BMW> & i8".into();
    alert.photo = Some("123.jpg".into());
    for simulated in [true, false] {
        alert.simulated = simulated;
        let html = render("Subject", &[&alert]);
        for text in [
            "&lt;BMW&gt; &amp; i8",
            "$79,000",
            "$9,250 below",
            "Down $4,000",
            "10.5% under its $88,250 estimate from 12",
            "ask $80,000 to $97,400",
            "1024sq/123.jpg",
            "View on Trade Me",
            "Found by BMW i8",
        ] {
            assert!(html.contains(text), "{text}");
        }
        assert!(!html.contains("<BMW>"));
        assert_eq!(html.contains("made up"), simulated);
    }
    let mime = String::from_utf8(parts("Subject", &[&alert]).formatted()).unwrap();
    for part in ["multipart/alternative", "text/plain", "text/html", "<mark>"] {
        assert!(mime.contains(part), "{part}");
    }
}
#[test]
fn a_digest_has_a_row_for_each_vehicle_until_gmail_would_cut_it() {
    let deal = Alert {
        photo: Some("123.jpg".into()),
        ..Alert::sample()
    };
    let listing = Alert {
        photo: None,
        deal: false,
        worth: None,
        dropped: None,
        ..deal.clone()
    };
    let html = render("Subject", &[&deal, &listing]);
    assert!(html.contains("1 deal and 1 new vehicle"));
    assert_eq!(html.matches("352x264c/123.jpg").count(), 1);
    assert_eq!(html.matches("ask $80,000 to $97,400").count(), 1);
    let html = render("Subject", &[&deal; 100]);
    assert!(html.contains("60 more"));
    assert_eq!(html.matches("2014 BMW i8").count(), 100);
    assert!(html.len() < 102_000, "{}", html.len());
}
