// Discord messages. Embeds allow one small picture each and no list layout, so
// these use components: https://docs.discord.com/developers/components/reference
use serde_json::{Value, json};

use crate::alert::{self, Alert, money};

// A webhook ignores components unless its address asks for them.
pub const QUERY: &str = "with_components=true";
const COMPONENTS: u32 = 1 << 15;
// Discord allows 40 components, and each card takes four.
const CARDS: usize = 8;
// Discord allows 4,000 characters. The rest is for the closing line.
const TEXT: usize = 3900;

pub struct Message {
    pub payload: Value,
    pub list: Option<String>,
}

// Listing titles and watch names must not become formatting.
fn clean(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !"[]*_~|`\\<>".contains(*c))
        .take(limit)
        .collect()
}
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}
fn text(content: impl Into<String>) -> Value {
    json!({"type":10,"content":content.into()})
}
fn separator() -> Value {
    json!({"type":14})
}

fn title(a: &Alert) -> String {
    let title = clean(&a.title, 80);
    match a.link() {
        Some(url) => format!("[{title}]({})", url.replace(')', "%29")),
        None => title,
    }
}
fn price(a: &Alert) -> String {
    let drop = a.dropped.map(|n| format!(" · down {}", money(n)));
    format!("**{}**{}", money(a.price), drop.unwrap_or_default())
}
// The same facts in the same order as a row on the dashboard.
fn facts(a: &Alert, heading: &str) -> String {
    let mut lines = vec![format!("{heading} {}", title(a))];
    let specs = clean(&a.specs(), 120);
    if !specs.is_empty() {
        lines.push(format!("-# {specs}"));
    }
    lines.push(price(a));
    if let Some(w) = a.bargain() {
        lines.push(format!(
            "**{} below** · estimate {} from {} similar",
            money(a.saving()),
            money(w.estimate),
            w.similar
        ));
    }
    lines.extend(a.range().map(|range| format!("-# {range}")));
    lines.extend(a.caution().map(|text| format!("-# {text}")));
    lines.join("\n")
}
fn line(a: &Alert) -> String {
    let below = a
        .is_deal()
        .then(|| format!(" · {} below", money(a.saving())));
    format!("{} · {}{}", title(a), price(a), below.unwrap_or_default())
}

fn message(parts: Vec<Value>) -> Value {
    json!({"flags":COMPONENTS,"allowed_mentions":{"parse":[]},
     "components":[{"type":17,"accent_color":0xfe551b,"components":parts}]})
}

fn single(a: &Alert) -> Value {
    let label = match (a.simulated, a.is_deal()) {
        (true, _) => "Test. This vehicle is made up.",
        (_, true) => "Deal",
        _ => "New vehicle",
    };
    let mut parts = vec![text(format!("-# {label}\n{}", facts(a, "##")))];
    if let Some(url) = a.image(true) {
        parts.push(json!({"type":12,"items":[{"media":{"url":url}}]}));
    }
    if let Some(found) = alert::found_by(&[a]) {
        parts.push(text(format!("-# {}", clean(&found, 300))));
    }
    message(parts)
}

// Cards first, then one line each, then a text file for what is left.
pub fn messages(alerts: &[&Alert]) -> Vec<Message> {
    if let [one] = alerts {
        return vec![Message {
            payload: single(one),
            list: None,
        }];
    }
    let header = format!(
        "## {}\n-# {}",
        alert::headline(alerts),
        clean(&alert::summary(alerts), 300)
    );
    let mut used = length(&header);
    let mut parts = vec![text(header)];
    let mut shown = 0;
    for a in alerts.iter().take(CARDS) {
        let facts = facts(a, "###");
        if used + length(&facts) > TEXT {
            break;
        }
        used += length(&facts);
        parts.push(separator());
        parts.push(match a.image(false) {
            Some(url) => json!({"type":9,"components":[text(facts)],
             "accessory":{"type":11,"media":{"url":url}}}),
            None => text(facts),
        });
        shown += 1;
    }
    let mut lines = vec![];
    for a in &alerts[shown..] {
        let line = line(a);
        if used + length(&line) + 1 > TEXT {
            break;
        }
        used += length(&line) + 1;
        lines.push(line);
    }
    shown += lines.len();
    let left = alerts.len() - shown;
    if left > 0 {
        lines.push(format!("-# {left} more in the list below"));
    }
    if !lines.is_empty() {
        parts.push(separator());
        parts.push(text(lines.join("\n")));
    }
    let mut messages = vec![Message {
        payload: message(parts),
        list: None,
    }];
    // Discord refuses a file next to components, so the list follows by itself.
    if left > 0 {
        messages.push(Message {
            payload: json!({"content":format!("All {} vehicles",alerts.len()),"allowed_mentions":{"parse":[]}}),
            list: Some(alert::plain(alerts)),
        });
    }
    messages
}

#[cfg(test)]
fn measure(value: &Value, components: &mut usize, characters: &mut usize) {
    match value {
        Value::Array(items) => items
            .iter()
            .for_each(|v| measure(v, components, characters)),
        Value::Object(fields) => {
            *components += usize::from(fields.contains_key("type"));
            *characters += fields
                .get("content")
                .and_then(Value::as_str)
                .map_or(0, length);
            fields
                .values()
                .for_each(|v| measure(v, components, characters));
        }
        _ => {}
    }
}
#[test]
fn a_digest_of_any_size_fits_discord() {
    let short = Alert {
        photo: Some("123.jpg".into()),
        ..Alert::sample()
    };
    let long = Alert {
        title: "🚗".repeat(200),
        location: Some("x".repeat(500)),
        watches: vec!["w".repeat(400)],
        ..short.clone()
    };
    for (alert, count, files) in [
        (&short, 1, 0),
        (&long, 1, 0),
        (&short, 9, 0),
        (&short, 500, 1),
        (&long, 500, 1),
    ] {
        let sent = messages(&vec![alert; count]);
        let (mut components, mut characters) = (0, 0);
        measure(
            &sent[0].payload["components"],
            &mut components,
            &mut characters,
        );
        assert!(
            components <= 40 && characters <= 4000,
            "{components} {characters}"
        );
        assert_eq!(sent.len() - 1, files);
        if let Some(Message { list, .. }) = sent.get(1) {
            let list = list.as_ref().unwrap();
            assert_eq!(list.matches(&alert.title).count(), count);
        }
    }
}
#[test]
fn text_from_a_listing_cannot_format_or_link() {
    let mut a = Alert::sample();
    a.title = "**Bold** [x](https://evil.example) <@1>".into();
    a.url = "https://evil.example/".into();
    a.watches.clear();
    let text = messages(&[&a])[0].payload.to_string();
    assert!(
        text.contains("## Bold x(https://evil.example) @1\\n"),
        "{text}"
    );
}
