//! Structured view model for generated summary Markdown.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Overview,
    Decisions,
    ActionItems,
    FollowUps,
    Generic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Bullet(String),
    Task { text: String, checked: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub kind: SectionKind,
    pub paragraphs: Vec<String>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SummaryDoc {
    pub sections: Vec<Section>,
}

impl Section {
    fn new(title: &str, kind: SectionKind) -> Self {
        Self {
            title: title.to_string(),
            kind,
            paragraphs: Vec::new(),
            items: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.paragraphs.is_empty() && self.items.is_empty()
    }
}

pub fn parse(markdown: &str) -> SummaryDoc {
    let mut sections = Vec::new();
    let mut current: Option<Section> = None;
    let mut paragraph: Vec<String> = Vec::new();

    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush_paragraph(&mut current, &mut paragraph);
            continue;
        }
        if let Some((level, title)) = heading(trimmed) {
            flush_paragraph(&mut current, &mut paragraph);
            push_section(&mut sections, &mut current);
            current = Some(Section::new(&title, classify(&title, level)));
            continue;
        }
        if let Some(item) = list_item(trimmed) {
            flush_paragraph(&mut current, &mut paragraph);
            let section = current.get_or_insert_with(|| Section::new("", SectionKind::Generic));
            section.items.push(item);
            continue;
        }
        paragraph.push(clean_inline(trimmed));
    }
    flush_paragraph(&mut current, &mut paragraph);
    push_section(&mut sections, &mut current);

    if sections.len() > 1 && is_document_title(&sections[0].title) {
        if sections[0].is_empty() {
            sections.remove(0);
        } else {
            sections[0].title = "Overview".to_string();
            sections[0].kind = SectionKind::Overview;
        }
    }
    SummaryDoc { sections }
}

fn flush_paragraph(current: &mut Option<Section>, paragraph: &mut Vec<String>) {
    if paragraph.is_empty() {
        return;
    }
    let text = paragraph.join(" ").trim().to_string();
    paragraph.clear();
    if text.is_empty() {
        return;
    }
    current
        .get_or_insert_with(|| Section::new("", SectionKind::Generic))
        .paragraphs
        .push(text);
}

fn push_section(sections: &mut Vec<Section>, current: &mut Option<Section>) {
    if let Some(section) = current.take() {
        if !section.is_empty() {
            sections.push(section);
        }
    }
}

fn heading(line: &str) -> Option<(usize, String)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = line[level..].trim().trim_end_matches('#').trim();
    if rest.is_empty() {
        return None;
    }
    Some((level, clean_inline(rest)))
}

fn list_item(line: &str) -> Option<Item> {
    let trimmed = line.trim_start();
    let rest = if let Some(rest) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
    {
        rest
    } else {
        let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        let rest = &trimmed[digits..];
        let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
        rest.strip_prefix(' ')?
    };
    let rest = rest.trim();
    if let Some(text) = rest.strip_prefix("[ ]") {
        return Some(Item::Task {
            text: clean_inline(text.trim()),
            checked: false,
        });
    }
    if let Some(text) = rest
        .strip_prefix("[x]")
        .or_else(|| rest.strip_prefix("[X]"))
    {
        return Some(Item::Task {
            text: clean_inline(text.trim()),
            checked: true,
        });
    }
    Some(Item::Bullet(clean_inline(rest)))
}

fn classify(title: &str, level: usize) -> SectionKind {
    let lower = title.to_lowercase();
    if has_any(
        &lower,
        &[
            "action",
            "next step",
            "task",
            "to do",
            "todo",
            "accion",
            "tarea",
            "pendiente",
        ],
    ) {
        SectionKind::ActionItems
    } else if has_any(&lower, &["decision", "acuerdo", "resolucion"]) {
        SectionKind::Decisions
    } else if has_any(&lower, &["follow", "seguimiento", "next meeting"]) {
        SectionKind::FollowUps
    } else if level == 1
        || has_any(
            &lower,
            &[
                "overview",
                "summary",
                "context",
                "discussion",
                "resumen",
                "contexto",
                "discusion",
            ],
        )
    {
        SectionKind::Overview
    } else {
        SectionKind::Generic
    }
}

fn has_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

fn is_document_title(title: &str) -> bool {
    let lower = title.trim().to_lowercase();
    matches!(
        lower.as_str(),
        "meeting summary" | "summary" | "resumen" | "resumen de la reunion"
    )
}

fn clean_inline(text: &str) -> String {
    let text = strip_links(text);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '*' | '`' => {}
            '_' => {
                if chars.peek() == Some(&'_') {
                    chars.next();
                } else {
                    out.push('_');
                }
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            _ => out.push(ch),
        }
    }
    out.trim().to_string()
}

fn strip_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(close) = after.find("](") else {
            out.push('[');
            rest = after;
            continue;
        };
        let label = &after[..close];
        let tail = &after[close + 2..];
        let Some(end) = tail.find(')') else {
            out.push('[');
            rest = after;
            continue;
        };
        out.push_str(label);
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sections_paragraphs_and_items() {
        let doc = parse(
            "# Meeting Summary\n\n## Overview\nWe reviewed the budget.\n\n## Decisions\n- Keep hiring flat.\n- Freeze contractors.\n\n## Action items\n- [ ] Update the sheet.\n- [x] Send numbers.\n\n## Follow-ups\n1. Review Monday.\n",
        );
        assert_eq!(doc.sections.len(), 4);
        assert_eq!(doc.sections[0].title, "Overview");
        assert_eq!(doc.sections[0].kind, SectionKind::Overview);
        assert_eq!(doc.sections[0].paragraphs, vec!["We reviewed the budget."]);
        assert_eq!(doc.sections[1].kind, SectionKind::Decisions);
        assert_eq!(doc.sections[1].items.len(), 2);
        assert_eq!(doc.sections[2].kind, SectionKind::ActionItems);
        assert_eq!(
            doc.sections[2].items[0],
            Item::Task {
                text: "Update the sheet.".to_string(),
                checked: false,
            }
        );
        assert_eq!(
            doc.sections[2].items[1],
            Item::Task {
                text: "Send numbers.".to_string(),
                checked: true,
            }
        );
        assert_eq!(doc.sections[3].kind, SectionKind::FollowUps);
        assert_eq!(
            doc.sections[3].items[0],
            Item::Bullet("Review Monday.".to_string())
        );
    }

    #[test]
    fn keeps_summary_body_when_document_title_has_content() {
        let doc = parse("# Meeting Summary\nShort overview.\n\n## Decisions\n- Ship it.\n");
        assert_eq!(doc.sections.len(), 2);
        assert_eq!(doc.sections[0].title, "Overview");
        assert_eq!(doc.sections[0].paragraphs, vec!["Short overview."]);
    }

    #[test]
    fn parses_text_without_headings() {
        let doc = parse("Just a paragraph.\n\n- A bullet.\n");
        assert_eq!(doc.sections.len(), 1);
        assert_eq!(doc.sections[0].paragraphs, vec!["Just a paragraph."]);
        assert_eq!(
            doc.sections[0].items,
            vec![Item::Bullet("A bullet.".to_string())]
        );
    }

    #[test]
    fn cleans_inline_markup_and_links() {
        let doc = parse("## Overview\nThis is **important** and [linked](https://example.com).\n");
        assert_eq!(
            doc.sections[0].paragraphs,
            vec!["This is important and linked."]
        );
    }

    #[test]
    fn classifies_spanish_sections() {
        let doc = parse("## Acciones\n- [ ] Enviar\n\n## Decisiones\n- Aprobar\n");
        assert_eq!(doc.sections[0].kind, SectionKind::ActionItems);
        assert_eq!(doc.sections[1].kind, SectionKind::Decisions);
    }
}
