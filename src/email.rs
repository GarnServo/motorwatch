use lettre::message::MultiPart;

use crate::alert::{Alert, number};
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

impl Alert {
    fn card(&self) -> String {
        let title = escape(&self.title);
        let specs = escape(&self.specs());
        let photo=self.image().map(|url|format!(r#"<img src="{url}" width="516" alt="" style="display:block;width:100%;max-width:516px;height:auto;border-radius:12px;margin:0 auto 24px">"#)).unwrap_or_default();
        let cta = if let Some(url) = self.link() {
            format!(
                r##"<p style="margin:24px 0 0"><a class="cta" href="{}" style="display:inline-block;background:#1c1917;color:white;border-radius:999px;padding:14px 22px;font-size:15px;text-decoration:none;font-weight:600">View on Trade Me &nbsp;→</a></p>"##,
                escape(url)
            )
        } else {
            String::new()
        };
        let price = number(self.price);
        if self.comparisons == 0 {
            return format!(
                "{photo}<h1>{title}</h1><p>{specs}</p><strong>NZ${price}</strong>{cta}"
            );
        }
        let median = number(self.median.round() as i64);
        let saving = number(self.saving());
        let discount = self.discount();
        let n = self.comparisons;
        format!(
            r##"{photo}
<h1 style="font-size:28px;font-weight:500;letter-spacing:-.7px;line-height:1.18;margin:0 0 8px">{title}</h1>
<p class="muted" style="font-size:15px;color:#57534d;margin:0 0 22px">{specs}</p>
<p style="font-size:32px;letter-spacing:-1px;font-weight:500;margin:0 0 12px">NZ${price}</p>
<span class="badge" style="display:inline-block;padding:6px 12px;background:#fff3eb;color:#ae380e;font-size:14px;border-radius:999px;font-weight:600">{discount:.1}% below median</span>
<p class="muted" style="margin:16px 0 0;color:#57534d;line-height:1.6">NZ${saving} below the NZ${median} median for {n} comparable listings. This vehicle is excluded from the comparison.</p>
{cta}"##
        )
    }
}

fn render(subject: &str, alert: &Alert) -> String {
    let label = if alert.simulated {
        "Test · Simulated deal"
    } else {
        "Deal alert"
    };
    let content = alert.card();
    let subject = escape(subject);
    format!(
        include_str!("email.html"),
        subject = subject,
        label = label,
        content = content
    )
}

pub fn parts(subject: &str, alerts: &[&Alert]) -> MultiPart {
    if let [one] = alerts {
        return MultiPart::alternative_plain_html(one.plain(), render(subject, one));
    }
    let mut content = String::new();
    for a in alerts {
        let title = escape(&a.title);
        let link = a
            .link()
            .map(|url| {
                format!(
                    r##"<a style="color:inherit" href="{}">{title}</a>"##,
                    escape(url)
                )
            })
            .unwrap_or(title);
        if a.comparisons == 0 {
            content.push_str(&format!(
                "<p>{link} · NZ${} · {}</p>",
                number(a.price),
                escape(&a.specs())
            ));
            continue;
        }
        content.push_str(&format!(r##"<div style="padding:16px 0;border-top:1px solid #a8a29e"><b>{link}</b><p class="muted" style="font-size:13px;margin:5px 0 10px">{}</p><strong>NZ${}</strong> &nbsp; <span class="badge" style="color:#ae380e;background:#fff3eb;padding:4px 8px;border-radius:12px">{:.1}% below</span><p class="muted" style="margin:8px 0 0;font-size:13px">Median NZ${} · {} comparisons</p></div>"##,escape(&a.specs()),number(a.price),a.discount(),number(a.median.round() as i64),a.comparisons));
    }
    let html = format!(
        include_str!("email.html"),
        subject = escape(subject),
        label = "Deal digest",
        content = content
    );
    MultiPart::alternative_plain_html(
        alerts
            .iter()
            .map(|a| a.plain())
            .collect::<Vec<_>>()
            .join("\n\n"),
        html,
    )
}
#[test]
fn deal_and_test_mime() {
    let mut alert = Alert::sample();
    for simulated in [true, false] {
        alert.simulated = simulated;
        let html = render("Motorwatch | <BMW> &", &alert);
        assert!(
            html.contains("NZ$79,000") && html.contains("10.5% below") && html.contains("NZ$9,250")
        );
        assert!(html.contains("&lt;BMW&gt; &amp;"));
        assert_eq!(html.contains("Simulated deal"), simulated);
        let mime = String::from_utf8(parts("Motorwatch", &[&alert]).formatted()).unwrap();
        for part in ["multipart/alternative", "text/plain", "text/html"] {
            assert!(mime.contains(part));
        }
    }
}
