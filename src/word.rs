//! Word files, made by Pandoc from the HTML that the pages are made of.
//! Formulas become formulas that can be edited in Word.
use std::{process::Stdio, time::Duration};

use loco_rs::{Error, Result};
use tokio::{io::AsyncWriteExt, process::Command, sync::Semaphore, time::timeout};

/// Styles and page size; made by `tools/word/reference.py`
const REFERENCE: &str = "assets/word/reference.docx";
pub const CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
/// Goes between a number and the paragraph that it belongs to.
const JOIN: &str = "<!--join-->";

/// How many files are made at the same time. Pandoc needs a lot of memory.
static RUNNING: Semaphore = Semaphore::const_new(2);

/// Rewrites what Pandoc does not know, and what is right in Word but looks
/// wrong in `LibreOffice`: a limit before a fraction and an operator at the end.
fn formula(tex: &str) -> String {
    let tex = tex
        .replace(r"\dbinom", r"\binom")
        .replace(r"\lim\limits_{", r"\lim_{");
    let mut out = String::new();
    let mut rest = tex.as_str();
    while let Some((before, after)) = rest.split_once(r"\lim_{") {
        let mut depth = 1;
        let end = after.find(|c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            depth == 0
        });
        let Some((below, after)) = end.map(|end| (&after[..end], &after[end + 1..])) else {
            break;
        };
        out.push_str(before);
        out.push_str(&format!(r"\underset{{{below}}}{{\text{{lim}}}}\,"));
        rest = after;
    }
    out.push_str(rest);
    let end = out.trim_end();
    let open = [
        "=", "+", "-", "&lt;", "&gt;", r"\cdot", r"\approx", r"\leq", r"\geq", r"\in",
    ];
    if open.iter().any(|operator| end.ends_with(operator)) {
        return format!(r"{end}\text{{ }}");
    }
    out
}

/// Turns the pages' HTML into what Pandoc understands. Texts are escaped in
/// it, so the tags searched for here are always our own.
fn prepare(html: &str) -> String {
    let html = html
        .replace(&format!("{JOIN}<p>"), "")
        .replace(JOIN, "</p>")
        .replace("src=\"/static/", "src=\"assets/static/");
    let mut out = String::with_capacity(html.len());
    let mut rest = html.as_str();
    while let Some((before, after)) = rest.split_once("<span class=\"math math-") {
        let Some((tex, after)) = after.split_once("</span>") else {
            break;
        };
        let (kind, tex) = tex.split_once("\">").unwrap_or(("inline", tex));
        let (open, close) = if kind == "display" {
            (r"\[", r"\]")
        } else {
            (r"\(", r"\)")
        };
        out.push_str(before);
        out.push_str(open);
        out.push_str(&formula(tex));
        out.push_str(close);
        rest = after;
    }
    out + rest
}

/// Makes a Word file of an HTML page.
///
/// # Errors
/// When Pandoc is not installed, fails or takes too long.
pub async fn from_html(html: &str) -> Result<Vec<u8>> {
    let _permit = RUNNING.acquire().await.map_err(Error::wrap)?;
    let mut pandoc = Command::new("pandoc")
        .args([
            "--from=html+tex_math_single_backslash",
            "--to=docx",
            "--output=-",
        ])
        .arg(format!("--reference-doc={REFERENCE}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| Error::Message(format!("cannot start pandoc: {e}")))?;
    let mut stdin = pandoc.stdin.take().ok_or(Error::InternalServerError)?;
    let input = prepare(html);
    // Both at once: Pandoc may write before it has read everything.
    let write = async move { stdin.write_all(input.as_bytes()).await };
    let run = async { tokio::join!(write, pandoc.wait_with_output()) };
    let (written, output) = timeout(Duration::from_secs(60), run)
        .await
        .map_err(|_| Error::string("pandoc takes too long"))?;
    let output = output?;
    let messages = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(Error::Message(format!("pandoc: {messages}")));
    }
    written?;
    if !messages.is_empty() {
        tracing::warn!(%messages, "pandoc");
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_for_libreoffice() {
        for (tex, expected) in [
            (r"x =", r"x =\text{ }"),
            (r"T = R + ", r"T = R +\text{ }"),
            (r"x = 3", r"x = 3"),
            (
                r"b = \lim\limits_{z \to x_{2}} \dfrac{a}{b}",
                r"b = \underset{z \to x_{2}}{\text{lim}}\, \dfrac{a}{b}",
            ),
            (r"\lim_{h \to 0} h", r"\underset{h \to 0}{\text{lim}}\, h"),
            (r"\sum\limits_{i=1}^n i", r"\sum\limits_{i=1}^n i"),
            (r"\lim x", r"\lim x"),
        ] {
            assert_eq!(formula(tex), expected);
        }
    }

    #[test]
    fn formulas_and_pictures() {
        let html = r#"<p><strong>1)</strong> <!--join--><p>A <span class="math math-inline">f&#39; &lt; \dbinom{n}{k}</span>.</p>
<img src="/static/figures/x.svg"><span class="math math-display">x &amp; y</span>"#;
        assert_eq!(
            prepare(html),
            r#"<p><strong>1)</strong> A \(f&#39; &lt; \binom{n}{k}\).</p>
<img src="assets/static/figures/x.svg">\[x &amp; y\]"#
        );
        assert_eq!(prepare("<p>1) <!--join--><ul>"), "<p>1) </p><ul>");
    }
}
