use super::parser::*;
use super::*;

const OLD: &str = "---\ntitle: Budget review\nstarted: 2026-12-10 15:44\n---\n\n\
    **Them** `00:02` · 15:44 · Punto uno.\n\
    **You** `00:08` · 15:44 · Punto dos.\n";

const NEW: &str = "---\ntitle: Budget: review\nstarted: 2026-12-10 15:44\nduration: 2520\n\
    summary_model: local\n---\n\n## Notes\n- `12:47` We can decide.\n\n\
    ## Transcript\n**Them** `00:02` · 15:44 · Punto uno.\n\n\
    ## Summary\n### Decisions\n1. Freeze hiring.\n";

#[test]
fn reads_files_without_sections() {
    let meeting = parse(OLD);
    assert_eq!(meeting.title, "Budget review");
    assert_eq!(meeting.lines.len(), 2);
    assert_eq!(meeting.lines[0].channel, 1);
    assert_eq!(meeting.lines[1].text, "Punto dos.");
    assert!(meeting.notes.is_empty());
    assert!(meeting.summary.is_none());
}

#[test]
fn reads_the_sectioned_format() {
    let meeting = parse(NEW);
    assert_eq!(meeting.title, "Budget: review");
    assert_eq!(meeting.duration, Some(2520));
    assert_eq!(meeting.lines.len(), 1);
    assert_eq!(meeting.notes.len(), 1);
    assert_eq!(meeting.notes[0].at, 767.0);
    assert_eq!(meeting.notes[0].text, "We can decide.");
    assert!(meeting.summary.unwrap().markdown.contains("Freeze hiring"));
}

#[test]
fn sections_can_be_reordered() {
    let text = "---\ntitle: Reordered\n---\n\n## Summary\nDone.\n\n\
        ## Transcript\n**You** `01:00` · hi\n\n## Notes\n- `00:10` note\n";
    let meeting = parse(text);
    assert_eq!(meeting.lines.len(), 1);
    assert_eq!(meeting.lines[0].at, 60.0);
    assert_eq!(meeting.notes.len(), 1);
    assert!(meeting.summary.unwrap().markdown.contains("Done."));
}

#[test]
fn lines_without_wall_clock_still_parse() {
    let line = parse_line("**Them** `01:02` · plain text").unwrap();
    assert_eq!(line.at, 62.0);
    assert_eq!(line.text, "plain text");
}

#[test]
fn speaker_labels_round_trip_and_keep_plain_them() {
    let plain = parse_line("**Them** `00:04` · hello").unwrap();
    assert_eq!(plain.channel, 1);
    assert_eq!(plain.speaker, None);
    assert_eq!(speaker_name(plain.channel, plain.speaker), "Them");
    let numbered = parse_line("**Them 2** `00:06` · hola").unwrap();
    assert_eq!(numbered.channel, 1);
    assert_eq!(numbered.speaker, Some(2));
    assert_eq!(transcript_line(&numbered), "**Them 2** `00:06` · hola");
    assert_eq!(speaker_name(0, None), "You");
    assert_eq!(speaker_name(1, Some(1)), "Them 1");
}

#[test]
fn writes_lines_back_in_the_same_shape() {
    let line = Line {
        at: 62.0,
        channel: 0,
        speaker: None,
        text: "hello".to_string(),
    };
    assert_eq!(transcript_line(&line), "**You** `01:02` · hello");
    assert_eq!(
        note_line(&Note {
            at: 767.0,
            text: "decide".to_string()
        }),
        "- `12:47` decide"
    );
    assert_eq!(
        note_line(&Note {
            at: 4512.0,
            text: "later".to_string()
        }),
        "- `1:15:12` later"
    );
    assert_eq!(parse_note("- `1:15:12` later").unwrap().at, 4512.0);
}

#[test]
fn active_line_follows_recorded_start_times() {
    let lines = vec![
        Line {
            at: 1.0,
            channel: 0,
            speaker: None,
            text: "one".to_string(),
        },
        Line {
            at: 3.0,
            channel: 1,
            speaker: None,
            text: "two".to_string(),
        },
        Line {
            at: 5.0,
            channel: 0,
            speaker: None,
            text: "three".to_string(),
        },
    ];
    assert_eq!(active_line(&lines, 0.5), None);
    assert_eq!(active_line(&lines, 1.0), Some(0));
    assert_eq!(active_line(&lines, 2.9), Some(0));
    assert_eq!(active_line(&lines, 3.0), Some(1));
    assert_eq!(active_line(&lines, 12.0), Some(2));
    assert_eq!(active_line(&lines, f64::NAN), None);
}

#[test]
fn active_line_handles_out_of_order_timestamps() {
    let lines = vec![
        Line {
            at: 4.0,
            channel: 1,
            speaker: None,
            text: "later".to_string(),
        },
        Line {
            at: 2.0,
            channel: 0,
            speaker: None,
            text: "earlier".to_string(),
        },
    ];
    assert_eq!(active_line(&lines, 1.0), None);
    assert_eq!(active_line(&lines, 2.0), Some(1));
    assert_eq!(active_line(&lines, 4.0), Some(0));
}

#[test]
fn notes_can_be_added_edited_and_removed_without_touching_the_rest() {
    let dir = std::env::temp_dir().join("tenca-notes-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("note.md");
    std::fs::write(
        &path,
        "---\ntitle: Notes test\nstarted: 2026-12-10 15:50\n---\n\n\
         ## Notes\n\n## Transcript\n**You** `00:01` · 15:50 · hello\n\n\
         ## Summary\nDone.\n",
    )
    .unwrap();

    add_note(&path, 90.0, "second note").unwrap();
    add_note(&path, 10.0, "first note").unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.notes.len(), 2);
    assert_eq!(meeting.notes[0].text, "first note");
    assert_eq!(meeting.notes[1].at, 90.0);
    assert_eq!(meeting.lines.len(), 1);
    assert_eq!(meeting.lines[0].text, "hello");
    assert!(meeting.summary.unwrap().markdown.contains("Done."));
    assert_eq!(meeting.title, "Notes test");

    update_note(&path, 0, "edited note").unwrap();
    assert_eq!(read(&path).unwrap().notes[0].text, "edited note");

    remove_note(&path, 0).unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.notes.len(), 1);
    assert_eq!(meeting.notes[0].text, "second note");
    assert_eq!(meeting.lines.len(), 1);
}

#[test]
fn multiline_notes_round_trip_without_losing_lines() {
    let dir = std::env::temp_dir().join("tenca-multiline-notes-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("meeting.md");
    std::fs::write(
        &path,
        "---\ntitle: Notes test\n---\n\n## Notes\n\n## Transcript\n",
    )
    .unwrap();

    add_note(&path, 70.0, "first  \nsecond  \n\nfourth").unwrap();
    add_note(&path, 80.0, "single").unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.notes.len(), 2);
    assert_eq!(meeting.notes[0].text, "first  \nsecond  \n\nfourth");
    assert_eq!(meeting.notes[1].text, "single");

    update_note(&path, 0, "edited  \nwith two lines  \nlast").unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.notes[0].text, "edited  \nwith two lines  \nlast");
    assert_eq!(meeting.notes[1].text, "single");
}

#[test]
fn write_notes_adds_a_section_to_old_files() {
    let dir = std::env::temp_dir().join("tenca-notes-old-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("old.md");
    std::fs::write(&path, "---\ntitle: Old\n---\n\n**You** `00:05` · hi\n").unwrap();
    add_note(&path, 5.0, "a note").unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.notes.len(), 1);
    assert_eq!(meeting.lines.len(), 1);
}

#[test]
fn summary_is_written_with_its_model() {
    let dir = std::env::temp_dir().join("tenca-summary-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("meeting.md");
    std::fs::write(
        &path,
        "---\ntitle: Budget\nstarted: 2026-12-10 15:50\n---\n\n\
         ## Notes\n- `00:30` note\n\n## Transcript\n**You** `00:01` · hi\n",
    )
    .unwrap();

    write_summary(&path, "### Decisions\n- Freeze hiring.", "test/model").unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.title, "Budget");
    assert_eq!(meeting.notes.len(), 1);
    assert_eq!(meeting.lines.len(), 1);
    let summary = meeting.summary.unwrap();
    assert!(summary.markdown.contains("Freeze hiring"));
    assert_eq!(summary.model.as_deref(), Some("test/model"));

    write_summary(&path, "### Follow-ups\n- Send sheet.", "other/model").unwrap();
    let meeting = read(&path).unwrap();
    let summary = meeting.summary.unwrap();
    assert!(summary.markdown.contains("Send sheet"));
    assert!(!summary.markdown.contains("Freeze hiring"));
    assert_eq!(summary.model.as_deref(), Some("other/model"));
    assert_eq!(meeting.lines.len(), 1);
    assert_eq!(meeting.notes.len(), 1);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("summary_model:").count(), 1);
    assert_eq!(text.matches("## Summary").count(), 1);
}

#[test]
fn summary_rewrite_replaces_all_of_its_subheadings() {
    let dir = std::env::temp_dir().join("tenca-summary-headings-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("meeting.md");
    std::fs::write(
        &path,
        "---\ntitle: Budget\nstarted: 2026-12-10 15:50\n---\n\n\
         ## Notes\n- `00:30` note\n\n## Transcript\n**You** `00:01` · hi\n",
    )
    .unwrap();

    write_summary(
        &path,
        "## Overview\nOld overview\n\n## Decisions\n- Old decision\n",
        "m1",
    )
    .unwrap();
    write_summary(
        &path,
        "## Overview\nNew overview\n\n## Follow-ups\n- [ ] New task\n",
        "m2",
    )
    .unwrap();
    let meeting = read(&path).unwrap();
    let summary = meeting.summary.unwrap();
    assert!(summary.markdown.contains("New overview"));
    assert!(summary.markdown.contains("New task"));
    assert!(!summary.markdown.contains("Old overview"));
    assert!(!summary.markdown.contains("Old decision"));
    assert_eq!(meeting.notes.len(), 1);
    assert_eq!(meeting.lines.len(), 1);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("## Summary").count(), 1);
    assert_eq!(text.matches("## Overview").count(), 1);
}

#[test]
fn summary_rewrite_before_another_section_leaves_it_intact() {
    let dir = std::env::temp_dir().join("tenca-summary-reordered-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("meeting.md");
    std::fs::write(
        &path,
        "---\ntitle: Reordered\n---\n\n## Summary\n## Overview\nOld.\n\n\
         ## Transcript\n**You** `01:00` · hi\n\n## Notes\n- `00:10` note\n",
    )
    .unwrap();
    write_summary(&path, "## Overview\nNew.", "m").unwrap();
    let meeting = read(&path).unwrap();
    let summary = meeting.summary.unwrap();
    assert!(summary.markdown.contains("New."));
    assert!(!summary.markdown.contains("Old."));
    assert_eq!(meeting.lines.len(), 1);
    assert_eq!(meeting.notes.len(), 1);
}

#[test]
fn insert_note_restores_a_removed_note_at_its_index() {
    let dir = std::env::temp_dir().join("tenca-insert-note-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("note.md");
    std::fs::write(
        &path,
        "---\ntitle: Notes test\nstarted: 2026-12-10 15:50\n---\n\n## Notes\n\n## Transcript\n**You** `00:01` · hi\n",
    )
    .unwrap();

    add_note(&path, 10.0, "first").unwrap();
    add_note(&path, 20.0, "second").unwrap();
    let removed = read(&path).unwrap().notes[0].clone();
    remove_note(&path, 0).unwrap();
    insert_note(&path, 0, removed.clone()).unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.notes.len(), 2);
    assert_eq!(meeting.notes[0], removed);
    assert_eq!(meeting.notes[1].text, "second");

    // An index past the end appends instead of panicking.
    insert_note(
        &path,
        99,
        Note {
            at: 30.0,
            text: "third".to_string(),
        },
    )
    .unwrap();
    assert_eq!(read(&path).unwrap().notes.last().unwrap().text, "third");
}

#[test]
fn reads_language_and_summary_language_front_matter() {
    let text = "---\ntitle: Reunión\nstarted: 2026-12-10 15:44\n\
                language: es\nsummary_language: en\n---\n\n## Transcript\n";
    let meeting = parse(text);
    assert_eq!(meeting.language.as_deref(), Some("es"));
    assert_eq!(meeting.summary_language.as_deref(), Some("en"));
}

#[test]
fn writes_and_clears_language_metadata() {
    let dir = std::env::temp_dir().join("tenca-language-meta-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("language.md");
    std::fs::write(
        &path,
        "---\ntitle: Language test\nstarted: 2026-12-10 15:50\n---\n\n\
         ## Transcript\n**You** `00:01` · hola\n",
    )
    .unwrap();

    write_summary_language(&path, Some("en")).unwrap();
    write_language(&path, "es").unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.language.as_deref(), Some("es"));
    assert_eq!(meeting.summary_language.as_deref(), Some("en"));

    write_summary_language(&path, None).unwrap();
    let meeting = read(&path).unwrap();
    assert_eq!(meeting.language.as_deref(), Some("es"));
    assert_eq!(meeting.summary_language, None);

    write_summary_language(&path, Some("es")).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text.lines()
            .filter(|line| line.starts_with("summary_language:"))
            .count(),
        1
    );
    assert_eq!(
        text.lines()
            .filter(|line| line.starts_with("language:"))
            .count(),
        1
    );
}
