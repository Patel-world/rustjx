//! Convert a rendered HTML document into Markdown for AI agents.
use html5ever::{ParseOpts, parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use url::Url;

/// Elements that carry navigation, scripts or other chrome rather than content.
const SKIPPED: &[&str] = &[
    "nav", "aside", "footer", "script", "style", "noscript", "template", "svg", "head", "form",
    "button", "select", "dialog", "iframe",
];

/// Link and image targets that are safe to hand on to a reader.
const SCHEMES: &[&str] = &["http", "https", "mailto", "tel"];

/// Elements nested deeper than this are reduced to their text, which bounds the
/// recursion below.
const MAX_DEPTH: usize = 256;

/// Convert `html` to Markdown, resolving relative links against `page_url`.
/// A page without a leading `#` heading gets its `<title>` as one.
pub(crate) fn convert(html: &str, page_url: &Url) -> String {
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
    limit_depth(&dom.document);
    let mut title = String::new();
    if let Some(head) = find_head(&dom.document) {
        find_title(&head, &mut title);
    }
    let root = content_root(&dom.document);
    let mut out = Writer {
        url: page_url,
        text: String::new(),
        list: Vec::new(),
        text_line: None,
        inline: false,
    };
    out.children(&root);
    let mut body = tidy(&out.text);
    if !body.is_empty() && !body.starts_with("# ") && !title.is_empty() {
        let mut heading = String::new();
        escape(&collapse(&title), &mut heading);
        body = format!("# {heading}\n\n{body}");
    }
    body
}

/// `text` on one line, with single spaces.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Backslash-escape the characters that are Markdown syntax inside a line.
fn escape(text: &str, out: &mut String) {
    let mut chars = text.chars().peekable();
    let mut previous = out.chars().next_back();
    while let Some(ch) = chars.next() {
        let next = chars.peek().copied();
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let syntax = match ch {
            '\\' | '`' | '*' | '[' | ']' | '<' => true,
            // Underscores within a word, as in `snake_case`, are literal.
            '_' => !(word(previous) && word(next)),
            '~' => previous == Some('~') || next == Some('~'),
            '&' => next.is_some_and(|c| c == '#' || c.is_ascii_alphanumeric()),
            _ => false,
        };
        if syntax {
            out.push('\\');
        }
        out.push(ch);
        previous = Some(ch);
    }
}

/// Where to put a backslash so that `line` does not start a heading, quote,
/// list, rule or fence.
fn block_marker(line: &str) -> Option<usize> {
    let ends = |rest: &str| rest.is_empty() || rest.starts_with(' ');
    let first = line.chars().next()?;
    match first {
        '>' => Some(0),
        '#' => ends(line.trim_start_matches('#')).then_some(0),
        '-' | '+' => (ends(&line[1..]) || line.starts_with("--")).then_some(0),
        '=' => line.trim_end().chars().all(|c| c == '=').then_some(0),
        '~' => line.starts_with("~~~").then_some(0),
        '0'..='9' => {
            let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
            let after = rest.strip_prefix(['.', ')'])?;
            ends(after).then_some(line.len() - rest.len())
        }
        _ => None,
    }
}

/// Replace everything below `MAX_DEPTH` with its text nodes, without recursing.
fn limit_depth(root: &Handle) {
    let mut open = vec![(root.clone(), 0)];
    while let Some((node, depth)) = open.pop() {
        if depth < MAX_DEPTH {
            let children = node.children.borrow();
            open.extend(children.iter().map(|c| (c.clone(), depth + 1)));
            continue;
        }
        let mut texts = Vec::new();
        let mut below: Vec<Handle> = node.children.borrow().iter().rev().cloned().collect();
        while let Some(child) = below.pop() {
            if excluded(&child) {
                continue;
            }
            if matches!(child.data, NodeData::Text { .. }) {
                texts.push(child);
            } else {
                below.extend(child.children.borrow().iter().rev().cloned());
            }
        }
        *node.children.borrow_mut() = texts;
    }
}

fn name(node: &Handle) -> Option<&str> {
    match &node.data {
        NodeData::Element { name, .. } => Some(&name.local),
        _ => None,
    }
}

fn attr(node: &Handle, wanted: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| &*a.name.local == wanted)
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

fn has_attr(node: &Handle, wanted: &str) -> bool {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs.borrow().iter().any(|a| &*a.name.local == wanted),
        _ => false,
    }
}

/// True for elements that never contribute content: chrome, hidden nodes and
/// anything marked `data-md-ignore`. Every traversal must check this.
fn excluded(node: &Handle) -> bool {
    name(node).is_some_and(|tag| SKIPPED.contains(&tag))
        || has_attr(node, "data-md-ignore")
        || has_attr(node, "hidden")
        || attr(node, "aria-hidden").as_deref() == Some("true")
}

/// The single `<main>` or, without one, the single `<article>`. A page with
/// several of them (e.g. a blog index) is converted from its `<body>`.
fn content_root(document: &Handle) -> Handle {
    let mut found = Vec::new();
    find_all(document, "main", &mut found);
    if found.is_empty() {
        find_all(document, "article", &mut found);
    }
    if found.len() != 1 {
        found.clear();
        find_all(document, "body", &mut found);
    }
    found.pop().unwrap_or_else(|| document.clone())
}

/// The outermost `tag` elements that are not excluded.
fn find_all(node: &Handle, tag: &str, found: &mut Vec<Handle>) {
    if excluded(node) {
        return;
    }
    if name(node) == Some(tag) {
        found.push(node.clone());
        return;
    }
    for child in node.children.borrow().iter() {
        find_all(child, tag, found);
    }
}

fn find_head(node: &Handle) -> Option<Handle> {
    if name(node) == Some("head") {
        return Some(node.clone());
    }
    if name(node) == Some("body") {
        return None;
    }
    node.children.borrow().iter().find_map(find_head)
}

/// Only called on `<head>`: a `<title>` in the body (e.g. an SVG title) is not
/// the document title.
fn find_title(node: &Handle, out: &mut String) {
    if name(node) == Some("title") {
        for child in node.children.borrow().iter() {
            if let NodeData::Text { contents } = &child.data {
                out.push_str(&contents.borrow());
            }
        }
        *out = out.trim().to_owned();
        return;
    }
    for child in node.children.borrow().iter() {
        if out.is_empty() {
            find_title(child, out);
        }
    }
}

struct Writer<'a> {
    url: &'a Url,
    text: String,
    /// One entry per open list: `Some(n)` is the next number of an ordered list.
    list: Vec<Option<usize>>,
    /// Where the latest line that begins with page text starts.
    text_line: Option<usize>,
    /// The output is placed inside a line, so it cannot start a block.
    inline: bool,
}

impl Writer<'_> {
    fn children(&mut self, node: &Handle) {
        for child in node.children.borrow().iter() {
            self.node(child);
        }
    }

    fn block(&mut self) {
        let t = self.text.trim_end_matches([' ', '\t']).len();
        self.text.truncate(t);
        if self.text.is_empty() || self.text.ends_with("\n\n") {
            return;
        }
        self.text.push_str(if self.text.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        });
    }

    fn inline_text(&self, node: &Handle) -> String {
        let mut inner = Writer {
            url: self.url,
            text: String::new(),
            list: Vec::new(),
            text_line: None,
            inline: true,
        };
        inner.children(node);
        inner.text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn node(&mut self, node: &Handle) {
        match &node.data {
            NodeData::Text { contents } => {
                self.page_text(&contents.borrow());
            }
            NodeData::Element { .. } => self.element(node),
            NodeData::Document => self.children(node),
            _ => {}
        }
    }

    /// Write text from the page, escaped so that it is not read as Markdown.
    fn page_text(&mut self, raw: &str) {
        let line = self.text.rfind('\n').map_or(0, |i| i + 1);
        if !self.inline && self.text.len() == line {
            self.text_line = Some(line);
        }
        let mut last_space = self.text.ends_with([' ', '\n']) || self.text.is_empty();
        let mut collapsed = String::new();
        for ch in raw.chars() {
            if !ch.is_whitespace() {
                collapsed.push(ch);
                last_space = false;
            } else if !last_space {
                collapsed.push(' ');
                last_space = true;
            }
        }
        escape(&collapsed, &mut self.text);
        // The marker can be split over several text nodes ("1", then ". ").
        if self.text_line == Some(line)
            && let Some(at) = block_marker(&self.text[line..])
        {
            self.text.insert(line + at, '\\');
        }
    }

    fn element(&mut self, node: &Handle) {
        let tag = name(node).unwrap_or_default();
        if excluded(node) {
            return;
        }
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = usize::from(tag.as_bytes()[1] - b'0');
                let content = self.inline_text(node);
                if !content.is_empty() {
                    self.block();
                    self.text
                        .push_str(&format!("{} {content}\n\n", "#".repeat(level)));
                }
            }
            "p" | "div" | "section" | "article" | "main" | "header" | "figure" | "figcaption"
            | "details" | "summary" | "address" | "body" | "html" | "dl" | "dt" | "dd" => {
                self.block();
                self.children(node);
                self.block();
            }
            "br" => self.text.push_str("  \n"),
            "hr" => {
                self.block();
                self.text.push_str("---\n\n");
            }
            "strong" | "b" => self.wrap(node, "**"),
            "em" | "i" => self.wrap(node, "*"),
            "del" | "s" => self.wrap(node, "~~"),
            "code" => self.code(node),
            "pre" => self.pre(node),
            "a" => self.link(node),
            "img" => self.image(node),
            "ul" | "ol" => {
                if self.list.is_empty() {
                    self.block();
                } else if !self.text.ends_with('\n') {
                    self.text.push('\n');
                }
                let start = (tag == "ol").then(|| {
                    attr(node, "start")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(1)
                });
                self.list.push(start);
                for child in node.children.borrow().iter() {
                    // A list directly inside a list still nests.
                    if matches!(name(child), Some("ul" | "ol")) {
                        if !self.text.ends_with('\n') {
                            self.text.push('\n');
                        }
                        let nested = self.render_item(|w| w.node(child));
                        self.indented("  ", "  ", &nested);
                    } else {
                        self.node(child);
                    }
                }
                self.list.pop();
                if self.list.is_empty() {
                    self.block();
                }
            }
            "li" => self.item(node),
            "blockquote" => {
                let mut inner = Writer {
                    url: self.url,
                    text: String::new(),
                    list: Vec::new(),
                    text_line: None,
                    inline: false,
                };
                inner.children(node);
                let quoted = tidy(&inner.text);
                if !quoted.is_empty() {
                    self.block();
                    for line in quoted.lines() {
                        self.text
                            .push_str(&format!("> {line}\n").replace("> \n", ">\n"));
                    }
                    self.text.push('\n');
                }
            }
            "table" => self.table(node),
            _ => self.children(node),
        }
    }

    /// Render the item on its own, then indent it under its marker so that
    /// paragraphs and other blocks stay inside the list.
    fn item(&mut self, node: &Handle) {
        if !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        let marker = match self.list.last_mut() {
            Some(Some(n)) => {
                let m = format!("{n}.");
                *n += 1;
                m
            }
            _ => "-".to_owned(),
        };
        let content = self.render_item(|w| w.children(node));
        let indent = " ".repeat(marker.len() + 1);
        self.indented(&format!("{marker} "), &indent, &content);
    }

    fn render_item(&self, render: impl FnOnce(&mut Writer)) -> String {
        let mut inner = Writer {
            url: self.url,
            text: String::new(),
            // Non-empty, so that nested lists stay tight.
            list: vec![None],
            text_line: None,
            inline: false,
        };
        render(&mut inner);
        tidy(&inner.text)
    }

    /// Append `content` with `first` before its first line and `rest` before
    /// every other non-empty line.
    fn indented(&mut self, first: &str, rest: &str, content: &str) {
        self.text.push_str(first);
        for (i, line) in content.lines().enumerate() {
            if i > 0 {
                self.text.push('\n');
                if !line.is_empty() {
                    self.text.push_str(rest);
                }
            }
            self.text.push_str(line);
        }
        self.text.push('\n');
    }

    /// Write an inline element, keeping the spaces at its edges outside the
    /// Markdown syntax (`<b>bold </b>next` is `**bold** next`).
    fn spaced(&mut self, node: &Handle, markdown: &str) {
        let mut raw = String::new();
        collect_text(node, &mut raw);
        self.space_if(raw.starts_with(char::is_whitespace));
        self.text.push_str(markdown);
        self.space_if(raw.ends_with(char::is_whitespace));
    }

    fn space_if(&mut self, wanted: bool) {
        if wanted && !self.text.is_empty() && !self.text.ends_with([' ', '\n']) {
            self.text.push(' ');
        }
    }

    fn wrap(&mut self, node: &Handle, mark: &str) {
        let mut content = self.inline_text(node);
        if !content.is_empty() {
            content = format!("{mark}{content}{mark}");
        }
        self.spaced(node, &content);
    }

    fn image(&mut self, node: &Handle) {
        let Some(src) = attr(node, "src") else {
            return;
        };
        let mut alt = String::new();
        escape(&collapse(&attr(node, "alt").unwrap_or_default()), &mut alt);
        match self.resolve(&src) {
            Some(src) => self.text.push_str(&format!("![{alt}]({src})")),
            // Keep the description of an image whose source is not linkable.
            None => self.text.push_str(&alt),
        }
    }

    fn code(&mut self, node: &Handle) {
        let mut raw = String::new();
        collect_text(node, &mut raw);
        let content = collapse(&raw);
        if content.is_empty() {
            self.spaced(node, "");
            return;
        }
        let mut ticks = "`".to_owned();
        while content.contains(&ticks) {
            ticks.push('`');
        }
        let pad = if content.starts_with('`') || content.ends_with('`') {
            " "
        } else {
            ""
        };
        self.spaced(node, &format!("{ticks}{pad}{content}{pad}{ticks}"));
    }

    fn resolve(&self, href: &str) -> Option<String> {
        // Check the parsed URL: parsing drops tabs, newlines and leading control
        // characters that would hide a scheme from a string comparison.
        self.url
            .join(href)
            .ok()
            .filter(|url| SCHEMES.contains(&url.scheme()))
            .map(String::from)
    }

    fn link(&mut self, node: &Handle) {
        let label = self.inline_text(node);
        let target = attr(node, "href").and_then(|h| self.resolve(&h));
        let markdown = match target {
            Some(url) if !label.is_empty() => format!("[{label}]({url})"),
            _ => label,
        };
        self.spaced(node, &markdown);
    }

    fn pre(&mut self, node: &Handle) {
        let code = node
            .children
            .borrow()
            .iter()
            .find(|c| name(c) == Some("code") && !excluded(c))
            .cloned();
        let source = code.as_ref().unwrap_or(node);
        let language = attr(source, "class")
            .or_else(|| attr(node, "class"))
            .and_then(|classes| {
                classes
                    .split_whitespace()
                    .find_map(|c| {
                        c.strip_prefix("language-")
                            .or_else(|| c.strip_prefix("lang-"))
                    })
                    .map(str::to_owned)
            })
            .or_else(|| attr(source, "data-language"))
            .unwrap_or_default();
        let mut raw = String::new();
        collect_text(source, &mut raw);
        let raw = raw.trim_matches('\n');
        let mut fence = "```".to_owned();
        while raw.contains(&fence) {
            fence.push('`');
        }
        self.block();
        self.text
            .push_str(&format!("{fence}{language}\n{raw}\n{fence}\n\n"));
    }

    fn table(&mut self, node: &Handle) {
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut header_cells = 0;
        collect_rows(node, self, &mut rows, &mut header_cells);
        for child in node.children.borrow().iter() {
            if name(child) == Some("caption") && !excluded(child) {
                self.block();
                self.children(child);
                self.block();
            }
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return;
        }
        self.block();
        for (i, row) in rows.iter().enumerate() {
            let mut cells = row.clone();
            cells.resize(width, String::new());
            self.text.push_str(&format!("| {} |\n", cells.join(" | ")));
            if i == 0 {
                self.text
                    .push_str(&format!("|{}\n", " --- |".repeat(width)));
            }
        }
        self.text.push('\n');
    }
}

fn collect_rows(node: &Handle, w: &Writer, rows: &mut Vec<Vec<String>>, header: &mut usize) {
    for child in node.children.borrow().iter() {
        if excluded(child) {
            continue;
        }
        match name(child) {
            Some("tr") => {
                let mut cells = Vec::new();
                for cell in child.children.borrow().iter() {
                    if matches!(name(cell), Some("td" | "th")) && !excluded(cell) {
                        if name(cell) == Some("th") {
                            *header += 1;
                        }
                        cells.push(w.inline_text(cell).replace('|', "\\|"));
                    }
                }
                rows.push(cells);
            }
            Some("thead" | "tbody" | "tfoot") => collect_rows(child, w, rows, header),
            _ => {}
        }
    }
}

fn collect_text(node: &Handle, out: &mut String) {
    if excluded(node) {
        return;
    }
    match &node.data {
        NodeData::Text { contents } => out.push_str(&contents.borrow()),
        NodeData::Element { .. } if name(node) == Some("br") => out.push('\n'),
        _ => {}
    }
    for child in node.children.borrow().iter() {
        collect_text(child, out);
    }
}

/// The backtick run that starts `line` (after any quote or list markers) and
/// the text following it.
fn backticks(line: &str) -> (usize, &str) {
    let mut rest = line.trim_start();
    loop {
        let number = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let next = rest
            .strip_prefix('>')
            .or_else(|| rest.strip_prefix("- "))
            .or_else(|| {
                number
                    .strip_prefix(". ")
                    .filter(|_| number.len() < rest.len())
            });
        match next {
            Some(next) => rest = next.trim_start(),
            None => break,
        }
    }
    let after = rest.trim_start_matches('`');
    (rest.len() - after.len(), after)
}

/// Collapse runs of blank lines (outside fences) and trim the result.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    // Length of the fence that opened the current code block.
    let mut fence: Option<usize> = None;
    for line in text.lines() {
        let (ticks, after) = backticks(line);
        match fence {
            // A shorter run is part of the code.
            Some(open) if ticks >= open && after.trim().is_empty() => fence = None,
            None if ticks >= 3 && !after.contains('`') => fence = Some(ticks),
            _ => {}
        }
        let fenced = fence.is_some();
        if !fenced && line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
            out.push('\n');
            continue;
        }
        blank = 0;
        if fenced {
            out.push_str(line);
        } else {
            out.push_str(line.trim_end());
            // Two trailing spaces are a hard line break (`<br>`).
            if line.ends_with("  ") {
                out.push_str("  ");
            }
        }
        out.push('\n');
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(html: &str) -> String {
        let url = Url::parse("https://example.test/docs/start").unwrap();
        convert(html, &url)
    }

    #[test]
    fn converts_content_and_drops_chrome() {
        let out = md(
            r#"<html><head><title>Guide</title><style>x{}</style></head><body>
            <nav><a href="/">Home</a></nav>
            <main><h1>Guide</h1><p>Hello <strong>big</strong> <a href="next">world</a>.</p>
            <div data-md-ignore>secret</div>
            <ul><li>one</li><li>two<ol><li>deep</li></ol></li></ul>
            <pre><code class="language-rust">fn main() {}
</code></pre>
            <table><thead><tr><th>A</th><th>B</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr></tbody></table>
            </main><footer>bye</footer><script>alert(1)</script></body></html>"#,
        );
        assert_eq!(
            out,
            "# Guide\n\nHello **big** [world](https://example.test/docs/next).\n\n- one\n- two\n  1. deep\n\n```rust\nfn main() {}\n```\n\n| A | B |\n| --- | --- |\n| 1 | 2 |"
        );
    }

    #[test]
    fn adds_title_when_body_has_none_and_skips_unsafe_links() {
        let out = md(
            r#"<title>T</title><p><a href="javascript:x()">bad</a> <img src="/a.png" alt="pic"></p>"#,
        );
        assert_eq!(out, "# T\n\nbad ![pic](https://example.test/a.png)");
    }

    #[test]
    fn title_comes_only_from_the_document_head() {
        // An SVG <title> in an ignored subtree must not become the heading.
        assert_eq!(
            md(
                r#"<body><div data-md-ignore><svg><title>Icon</title></svg></div><p>kept</p></body>"#
            ),
            "kept"
        );
        // A body SVG <title> is not the document title either.
        assert_eq!(md("<p>kept</p><svg><title>Icon</title></svg>"), "kept");
        // The real head title still works.
        assert_eq!(
            md(
                "<head><title>Real</title></head><body><svg><title>Icon</title></svg><p>kept</p></body>"
            ),
            "# Real\n\nkept"
        );
    }

    #[test]
    fn ignore_marker_applies_to_every_part_of_the_document() {
        // Root, table rows and cells, code blocks and nested code content.
        assert_eq!(md("<main data-md-ignore>gone</main><p>kept</p>"), "kept");
        assert_eq!(
            md("<main hidden>gone</main><article>kept</article>"),
            "kept"
        );
        let table = md("<table><tr><th>A</th><th data-md-ignore>X</th></tr>\
             <tr data-md-ignore><td>no</td><td>no</td></tr>\
             <tr><td>1</td><td data-md-ignore>y</td></tr></table>");
        assert_eq!(table, "| A |\n| --- |\n| 1 |");
        let code =
            md("<pre><code>a<span data-md-ignore>SECRET</span><b hidden>H</b>b</code></pre>");
        assert_eq!(code, "```\nab\n```");
        assert_eq!(md("<pre data-md-ignore><code>x</code></pre><p>k</p>"), "k");
        assert_eq!(
            md("<pre><code data-md-ignore>x</code>tail</pre>"),
            "```\ntail\n```"
        );
        assert_eq!(
            md("<p>a <code>b<i data-md-ignore>c</i></code></p>"),
            "a `b`"
        );
    }

    #[test]
    fn paragraphs_stay_inside_their_list_items() {
        assert_eq!(
            md("<ol><li><p>Install</p></li><li><p>Build</p></li></ol>"),
            "1. Install\n2. Build"
        );
        assert_eq!(
            md("<ol><li><p>One</p><p>Two</p><ul><li><p>sub</p></li></ul></li></ol>"),
            "1. One\n\n   Two\n\n   - sub"
        );
        assert_eq!(
            md("<ul><li><pre><code>a  \n\n\nb</code></pre></li></ul>"),
            "- ```\n  a  \n\n\n  b\n  ```"
        );
    }

    #[test]
    fn a_list_directly_inside_a_list_stays_nested() {
        assert_eq!(
            md("<ul><li>a</li><ul><li>b</li></ul><li>c</li></ul>"),
            "- a\n  - b\n- c"
        );
    }

    #[test]
    fn shorter_inner_fences_do_not_close_a_code_block() {
        let sample = "```rust\nfn a() {}  \n\n\n\nfn b() {}\n```";
        assert_eq!(
            md(&format!("<pre><code>{sample}</code></pre>")),
            format!("````\n{sample}\n````")
        );
        assert_eq!(
            md("<blockquote><pre><code>```\nx  \n```</code></pre></blockquote>"),
            "> ````\n> ```\n> x  \n> ```\n> ````"
        );
    }

    #[test]
    fn text_that_looks_like_markdown_is_escaped() {
        for (html, expected) in [
            ("<p>``` not code</p>", r"\`\`\` not code"),
            ("<p># no heading</p>", r"\# no heading"),
            ("<p>- no list</p>", r"\- no list"),
            ("<p>&gt; no quote</p>", r"\> no quote"),
            ("<p>1<!-- -->. no list</p>", r"1\. no list"),
            ("<p>a<br>---</p>", "a  \n\\---"),
            (
                "<p>&lt;div&gt; *x* [y](z) _w_</p>",
                r"\<div> \*x\* \[y\](z) \_w\_",
            ),
            ("<p>&amp;copy; a &amp; b</p>", r"\&copy; a & b"),
        ] {
            assert_eq!(md(html), expected, "{html}");
        }
    }

    #[test]
    fn ordinary_text_and_code_are_not_escaped() {
        assert_eq!(
            md("<h2>1. Setup</h2><p>snake_case, C#, -5 and 3.5</p>"),
            "## 1. Setup\n\nsnake_case, C#, -5 and 3.5"
        );
        assert_eq!(md("<p><code>a_*[0] &lt;T&gt;</code></p>"), "`a_*[0] <T>`");
        assert_eq!(md("<p><code>```</code></p>"), "```` ``` ````");
        assert_eq!(md("<pre><code># *a*</code></pre>"), "```\n# *a*\n```");
    }

    #[test]
    fn only_safe_link_schemes_are_kept() {
        for href in [
            "javascript:x()",
            "java&#9;script:x()",
            "java&#10;script:x()",
            "java&#13;script:x()",
            "&#1;javascript:x()",
            " JavaScript:x()",
            "vbscript:x",
            "data:text/html,x",
            "file:///etc/passwd",
        ] {
            assert_eq!(md(&format!(r#"<a href="{href}">x</a>"#)), "x", "{href}");
            assert_eq!(md(&format!(r#"<img src="{href}" alt="i">"#)), "i", "{href}");
        }
        assert_eq!(
            md(r#"<a href="mailto:a@b.test">m</a> <a href="tel:+1">t</a>"#),
            "[m](mailto:a@b.test) [t](tel:+1)"
        );
    }

    #[test]
    fn deeply_nested_pages_do_not_overflow_the_stack() {
        for tag in ["div", "blockquote", "span"] {
            let html = format!(
                "{}deep<b hidden>no</b>{}",
                format!("<{tag}>").repeat(5_000),
                format!("</{tag}>").repeat(5_000)
            );
            assert!(md(&html).ends_with("deep"), "{tag}");
        }
        let list = "<ul><li>".repeat(1_000) + "deep";
        assert!(md(&list).ends_with("deep"));
    }

    #[test]
    fn several_articles_are_all_kept() {
        for tag in ["article", "main"] {
            let html = format!("<nav>n</nav><{tag}>one</{tag}><{tag}>two</{tag}>");
            assert_eq!(md(&html), "one\n\ntwo", "{tag}");
        }
        assert_eq!(md("<p>out</p><article>in</article>"), "in");
    }

    #[test]
    fn spaces_at_the_edges_of_inline_elements_are_kept() {
        assert_eq!(
            md("<p>a<strong> bold </strong>next <em>x </em> y</p>"),
            "a **bold** next *x* y"
        );
        assert_eq!(
            md("<p><a href=\"/l\">link </a>and<code> c </code>end<b> </b>.</p>"),
            "[link](https://example.test/l) and `c` end ."
        );
    }

    #[test]
    fn captions_definitions_and_multiline_attributes() {
        assert_eq!(
            md("<table><caption># Cap</caption><tr><th>A</th></tr></table>"),
            "\\# Cap\n\n| A |\n| --- |"
        );
        assert_eq!(md("<dl><dt>Term</dt><dd>Def</dd></dl>"), "Term\n\nDef");
        assert_eq!(
            md("<head><title>a\n  b</title></head><img src=\"/i\" alt=\"two\nlines\">"),
            "# a b\n\n![two lines](https://example.test/i)"
        );
    }

    #[test]
    fn line_breaks_survive() {
        assert_eq!(md("<p>a<br>b</p>"), "a  \nb");
        assert_eq!(md("<ul><li>a <br>b</li></ul>"), "- a  \n  b");
        assert_eq!(md("<h2>a<br>b</h2>"), "## a b");
    }

    #[test]
    fn fences_longer_than_embedded_backticks() {
        let out = md("<pre><code>a ``` b</code></pre>");
        assert!(out.starts_with("````\na ``` b\n````"), "{out}");
    }
}
