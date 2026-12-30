use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn meeting_tabs(
        &mut self,
        lines: &[meeting::Line],
        notes: &[Note],
        summary: &Option<meeting::Summary>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let transcript_meta = if lines.len() == 1 {
            tr!("{count} line", count = 1)
        } else {
            tr!("{count} lines", count = lines.len())
        };
        let notes_meta = if notes.len() == 1 {
            tr!("{count} note", count = 1)
        } else {
            tr!("{count} notes", count = notes.len())
        };
        let summary_meta = if summary
            .as_ref()
            .is_some_and(|entry| !entry.markdown.trim().is_empty())
        {
            tr!("Ready")
        } else {
            tr!("No summary yet")
        };
        div().w_full().px(px(10.)).pt(px(10.)).pb(px(10.)).child(
            div()
                .h_flex()
                .items_stretch()
                .gap_1()
                .w_full()
                .p_1()
                .rounded(px(12.))
                .bg(cx.theme().muted)
                .child(meeting_tab(
                    "meeting-tab-transcript",
                    IconName::FileText,
                    tr!("Transcript"),
                    transcript_meta,
                    self.tab == Tab::Transcript,
                    Tab::Transcript,
                    window,
                    cx,
                ))
                .child(meeting_tab(
                    "meeting-tab-notes",
                    IconName::NotebookPen,
                    tr!("Notes"),
                    notes_meta,
                    self.tab == Tab::Notes,
                    Tab::Notes,
                    window,
                    cx,
                ))
                .child(meeting_tab(
                    "meeting-tab-summary",
                    IconName::Sparkles,
                    tr!("Summary"),
                    summary_meta,
                    self.tab == Tab::Summary,
                    Tab::Summary,
                    window,
                    cx,
                )),
        )
    }

    pub(crate) fn meeting_heading(
        &mut self,
        path: &Path,
        subtitle: String,
        cx: &mut Context<Self>,
    ) -> Div {
        let for_reveal = path.to_path_buf();
        let for_copy = path.to_path_buf();
        let title_text = self
            .sessions
            .iter()
            .find(|entry| entry.path == path)
            .map(title_of)
            .unwrap_or_else(|| tr!("Meeting"));
        let title_row = if self.renaming {
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .children(self.title_input.as_ref().map(|input| {
                            Input::new(input)
                                .accessibility_id("meeting-title-input")
                                .aria_label(tr!("Meeting title"))
                        })),
                )
                .child(
                    Button::new("rename-done")
                        .accessibility_id("meeting-rename-done")
                        .primary()
                        .compact()
                        .icon(IconName::Check)
                        .label(tr!("Save title"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.renaming = false;
                            this.refresh_sessions(cx);
                            cx.notify();
                        })),
                )
        } else {
            let rename = Button::new("rename")
                .accessibility_id("meeting-rename")
                .ghost()
                .compact()
                .icon(IconName::Pencil)
                .accessibility_label(tr!("Rename"))
                .tooltip(tr!("Rename"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.renaming = true;
                    cx.notify();
                }));
            let reveal = Button::new("reveal")
                .accessibility_id("meeting-reveal")
                .ghost()
                .compact()
                .icon(IconName::FolderOpen)
                .accessibility_label(reveal_label())
                .tooltip(reveal_label())
                .on_click(move |_, _, _| {
                    platform::reveal(&for_reveal);
                });
            let copied_markdown = self.copied_active(Copied::Markdown, path);
            let copy = Button::new("copy")
                .accessibility_id("meeting-copy")
                .ghost()
                .compact()
                .icon(if copied_markdown {
                    IconName::Check
                } else {
                    IconName::Copy
                })
                .accessibility_label(if copied_markdown {
                    tr!("Copied")
                } else {
                    tr!("Copy Markdown")
                })
                .tooltip(if copied_markdown {
                    tr!("Copied")
                } else {
                    tr!("Copy")
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.copy_markdown(&for_copy, cx);
                }));
            let delete = Button::new("delete")
                .accessibility_id("meeting-delete")
                .custom(danger_ghost(cx))
                .compact()
                .icon(IconName::Trash)
                .accessibility_label(tr!("Delete"))
                .tooltip(tr!("Delete"))
                .disabled(self.summary_target.as_deref() == Some(path))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_delete = true;
                    this.confirm_audio_delete = false;
                    cx.notify();
                }));
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .min_w_0()
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new(title_text)
                            .text_3xl()
                            .line_height(rems(2.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_normal(),
                    ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(4.))
                        .flex_shrink_0()
                        .child(rename)
                        .child(reveal)
                        .child(copy)
                        .child(delete),
                )
        };
        let heading = div()
            .h_flex()
            .items_center()
            .gap_3()
            .w_full()
            .child(page_icon(IconName::FileText, cx))
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(title_row)
                    .child(
                        Label::new(subtitle)
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            );

        let top = div().v_flex().gap_4().w_full().child(heading);
        top
    }

    pub(crate) fn meeting_filter_bar(
        &mut self,
        path: &Path,
        lines: &[meeting::Line],
        active_line: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.tab == Tab::Transcript && !lines.is_empty() {
            let you = lines.iter().filter(|line| line.channel == 0).count();
            let mut remote_speakers: Vec<Option<usize>> = Vec::new();
            for line in lines {
                if line.channel != 0 && !remote_speakers.contains(&line.speaker) {
                    remote_speakers.push(line.speaker);
                }
            }
            remote_speakers.sort_by_key(|speaker| speaker.map(|n| n as isize).unwrap_or(-1).max(0));
            let mut filters = vec![
                (
                    SpeakerFilter::All,
                    tr!("All ({count})", count = lines.len()),
                ),
                (SpeakerFilter::You, tr!("You ({count})", count = you)),
            ];
            for speaker in remote_speakers {
                let count = lines
                    .iter()
                    .filter(|line| line.channel != 0 && line.speaker == speaker)
                    .count();
                filters.push((
                    SpeakerFilter::Them(speaker),
                    tr!(
                        "{who} ({count})",
                        who = meeting::speaker_label(1, speaker),
                        count = count
                    ),
                ));
            }
            let filter_choices: Vec<SpeakerFilter> =
                filters.iter().map(|(filter, _)| *filter).collect();
            let selected_filter = filters
                .iter()
                .position(|(filter, _)| *filter == self.speaker)
                .unwrap_or(0);
            let filter_tabs = TabBar::new("speaker-filters")
                .segmented()
                .flex_1()
                .min_w_0()
                .selected_index(selected_filter)
                .on_click(cx.listener(move |this, index: &usize, _, cx| {
                    if let Some(filter) = filter_choices.get(*index) {
                        this.speaker = *filter;
                        this.transcript_scroll = ScrollHandle::new();
                        cx.notify();
                    }
                }))
                .children(
                    filters
                        .into_iter()
                        .map(|(_, label)| UiTab::new().label(label).rounded(cx.theme().radius)),
                );
            let filter_group = div()
                .id("transcript-filters")
                .h_flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .child(filter_tabs);
            let mut bar = div()
                .h_flex()
                .items_center()
                .gap_2()
                .w_full()
                .px(px(12.))
                .py(px(8.))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(filter_group);
            if active_line.is_some() && !self.follow_playback {
                bar = bar.child(
                    primary_outline_button("current-line", cx)
                        .accessibility_id("transcript-current-line")
                        .flex_shrink_0()
                        .icon(IconName::ArrowDown)
                        .label(tr!("Current line"))
                        .tooltip(tr!("Jump to the line being played"))
                        .on_click(cx.listener(|this, _, _, cx| this.follow_current_line(cx))),
                );
            }
            let transcript_path = path.to_path_buf();
            let copied_transcript = self.copied_active(Copied::Transcript, path);
            bar = bar
                .child(
                    Button::new("copy-transcript")
                        .accessibility_id("copy-transcript")
                        .ghost()
                        .compact()
                        .flex_shrink_0()
                        .icon(if copied_transcript {
                            IconName::Check
                        } else {
                            IconName::Copy
                        })
                        .label(tr!("Copy transcript"))
                        .accessibility_label(if copied_transcript {
                            tr!("Copied transcript")
                        } else {
                            tr!("Copy transcript")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.copy_export(ExportKind::Transcript, cx)
                        })),
                )
                .child(
                    Button::new("save-transcript")
                        .accessibility_id("save-transcript")
                        .outline()
                        .compact()
                        .flex_shrink_0()
                        .icon(IconName::FileDown)
                        .label(ExportKind::Transcript.save_label())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.save_export(&transcript_path, ExportKind::Transcript, cx)
                        })),
                );
            Some(bar)
        } else {
            None
        }
    }
}

fn meeting_tab(
    id: &'static str,
    icon: IconName,
    title: String,
    meta: String,
    selected: bool,
    target: Tab,
    window: &mut Window,
    cx: &mut Context<Tenca>,
) -> impl IntoElement {
    let focus = window
        .use_keyed_state(format!("meeting-tab-focus-{id}"), cx, |_, cx| {
            cx.focus_handle()
        })
        .read(cx)
        .clone();
    let aria_label = format!("{title} {meta}");
    let accent = cx.theme().accent;
    let accent_foreground = cx.theme().accent_foreground;
    let primary = cx.theme().primary;
    let muted = cx.theme().muted;
    let muted_foreground = cx.theme().muted_foreground;
    let title_color = if selected {
        cx.theme().foreground
    } else {
        muted_foreground
    };
    let meta_color = if selected {
        muted_foreground
    } else {
        muted_foreground.opacity(0.85)
    };
    let hover_bg = if selected {
        accent
    } else {
        muted.opacity(0.55)
    };
    div()
        .id(id)
        .h_flex()
        .items_center()
        .gap_2()
        .flex_1()
        .min_w_0()
        .px(px(10.))
        .py(px(8.))
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(if selected {
            primary.opacity(0.35)
        } else {
            primary.opacity(0.0)
        })
        .bg(if selected {
            accent
        } else {
            muted.opacity(0.0)
        })
        .cursor_pointer()
        .track_focus(&focus)
        .tab_index(0)
        .role(gpui::Role::Tab)
        .aria_selected(selected)
        .aria_label(aria_label)
        .focus_visible(move |style| style.border_color(primary))
        .hover(move |style| style.bg(hover_bg))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.tab = target;
            cx.notify();
        }))
        .child(
            Icon::new(icon)
                .size(px(16.))
                .text_color(if selected {
                    accent_foreground
                } else {
                    muted_foreground
                }),
        )
        .child(
            div()
                .v_flex()
                .gap(px(1.))
                .min_w_0()
                .child(
                    Label::new(title)
                        .text_sm()
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(title_color)
                        .truncate(),
                )
                .child(
                    Label::new(meta)
                        .text_xs()
                        .text_color(meta_color)
                        .truncate(),
                ),
        )
}
