use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn meeting_tabs(&mut self, notes: &[Note], cx: &mut Context<Self>) -> TabBar {
        let notes_label = if notes.is_empty() {
            tr!("Notes")
        } else {
            tr!("Notes ({count})", count = notes.len())
        };
        let tabs = TabBar::new("meeting-tabs")
            .segmented()
            .selected_index(match self.tab {
                Tab::Transcript => 0,
                Tab::Notes => 1,
                Tab::Summary => 2,
            })
            .on_click(cx.listener(|this, index: &usize, _window, cx| {
                this.tab = match *index {
                    0 => Tab::Transcript,
                    1 => Tab::Notes,
                    _ => Tab::Summary,
                };
                cx.notify();
            }))
            .children(vec![
                UiTab::new().label(tr!("Transcript")).rounded_md(),
                UiTab::new().label(notes_label).rounded_md(),
                UiTab::new().label(tr!("Summary")).rounded_md(),
            ]);
        tabs
    }

    pub(crate) fn meeting_heading(
        &mut self,
        path: &Path,
        subtitle: String,
        compact_actions: bool,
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
        let (title_row, actions_row) = if self.renaming {
            let row = div()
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
                );
            (row, None)
        } else {
            let mut rename = Button::new("rename")
                .accessibility_id("meeting-rename")
                .ghost()
                .compact()
                .icon(IconName::Pencil)
                .accessibility_label(tr!("Rename"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.renaming = true;
                    cx.notify();
                }));
            let mut reveal = Button::new("reveal")
                .accessibility_id("meeting-reveal")
                .ghost()
                .compact()
                .icon(IconName::FolderOpen)
                .accessibility_label(reveal_label())
                .on_click(move |_, _, _| {
                    platform::reveal(&for_reveal);
                });
            let copied_markdown = self.copied_active(Copied::Markdown, path);
            let mut copy = Button::new("copy")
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.copy_markdown(&for_copy, cx);
                }));
            let mut delete = Button::new("delete")
                .accessibility_id("meeting-delete")
                .custom(danger_ghost(cx))
                .compact()
                .icon(IconName::Trash)
                .accessibility_label(tr!("Delete"))
                .disabled(self.summary_target.as_deref() == Some(path))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_delete = true;
                    this.confirm_audio_delete = false;
                    cx.notify();
                }));
            if compact_actions {
                rename = rename.tooltip(tr!("Rename"));
                reveal = reveal.tooltip(reveal_label());
                copy = copy.tooltip(if copied_markdown {
                    tr!("Copied")
                } else {
                    tr!("Copy")
                });
                delete = delete.tooltip(tr!("Delete"));
            } else {
                rename = rename.label(tr!("Rename"));
                reveal = reveal.label(reveal_label());
                copy = copy.label(tr!("Copy Markdown"));
                delete = delete.label(tr!("Delete"));
            }
            let title = div().w_full().min_w_0().child(
                Label::new(title_text)
                    .text_3xl()
                    .line_height(rems(2.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal(),
            );
            let actions = div()
                .h_flex()
                .items_center()
                .gap(if compact_actions { px(4.) } else { px(12.) })
                .flex_shrink_0()
                .child(rename)
                .child(reveal)
                .child(copy)
                .child(delete);
            (title, Some(actions))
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
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .child(title_row)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .w_full()
                            .min_w_0()
                            .child(
                                Label::new(subtitle)
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .children(actions_row),
                    ),
            );

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(heading)
            .child(divider(cx));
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
                    "speaker-all".to_string(),
                    tr!("All ({count})", count = lines.len()),
                ),
                (
                    SpeakerFilter::You,
                    "speaker-you".to_string(),
                    tr!("You ({count})", count = you),
                ),
            ];
            for speaker in remote_speakers {
                let count = lines
                    .iter()
                    .filter(|line| line.channel != 0 && line.speaker == speaker)
                    .count();
                let id = match speaker {
                    Some(number) => format!("speaker-them-{number}"),
                    None => "speaker-them".to_string(),
                };
                filters.push((
                    SpeakerFilter::Them(speaker),
                    id,
                    tr!(
                        "{who} ({count})",
                        who = meeting::speaker_label(1, speaker),
                        count = count
                    ),
                ));
            }
            let filter_choices: Vec<SpeakerFilter> =
                filters.iter().map(|(filter, _, _)| *filter).collect();
            let selected_filter = filters
                .iter()
                .position(|(filter, _, _)| *filter == self.speaker)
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
                        .map(|(_, _, label)| UiTab::new().label(label).rounded_md()),
                );
            let filter_group = div()
                .id("transcript-filters")
                .h_flex()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .child(Icon::new(IconName::ListFilter).text_color(cx.theme().muted_foreground))
                .child(
                    Label::new(tr!("Speaker"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .flex_shrink_0(),
                )
                .child(filter_tabs);
            let mut bar = toolbar(cx).child(filter_group);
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
