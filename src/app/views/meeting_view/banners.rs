use crate::app::prelude::*;
use crate::app::*;

impl Tenca {
    pub(crate) fn meeting_delete_banner(&mut self, path: &Path, cx: &mut Context<Self>) -> Option<Div> {
        if self.confirm_delete {
            let delete_path = path.to_path_buf();
            let delete_blocked = self.summary_target.as_deref() == Some(path);
            Some(
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().danger.opacity(0.35))
                    .bg(cx.theme().danger.opacity(0.06))
                    .px_4()
                    .py_3()
                    .child(
                        div().flex_1().min_w_0().child(
                            Label::new("Delete this meeting? Its markdown file and recording are removed from disk.")
                                .text_sm(),
                        ),
                    )
                    .child(
                        Button::new("confirm-delete")
                            .danger()
                            .compact()
                            .icon(IconName::Trash)
                            .label("Delete")
                            .disabled(delete_blocked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_meeting(&delete_path, cx)
                            })),
                    )
                    .child(
                        Button::new("cancel-delete")
                            .ghost()
                            .compact()
                            .icon(IconName::X)
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_delete = false;
                                cx.notify();
                            })),
                    ),
            )
        } else {
            None
        }
    }

    pub(crate) fn meeting_audio_delete_banner(&mut self, path: &Path, has_audio: bool, cx: &mut Context<Self>) -> Option<Div> {
        if self.confirm_audio_delete && has_audio && !self.confirm_delete {
            let audio_meeting = path.to_path_buf();
            Some(
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().danger.opacity(0.35))
                    .bg(cx.theme().danger.opacity(0.06))
                    .px_4()
                    .py_3()
                    .child(
                        div().flex_1().min_w_0().child(
                            Label::new("Delete the meeting audio? The transcript, notes, summary and markdown stay.")
                                .text_sm(),
                        ),
                    )
                    .child(
                        Button::new("confirm-delete-audio")
                            .danger()
                            .compact()
                            .icon(IconName::Trash)
                            .label("Delete audio")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_audio(&audio_meeting, cx)
                            })),
                    )
                    .child(
                        Button::new("cancel-delete-audio")
                            .ghost()
                            .compact()
                            .icon(IconName::X)
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_audio_delete = false;
                                cx.notify();
                            })),
                    ),
            )
        } else {
            None
        }
    }

    pub(crate) fn meeting_note_undo_banner(&mut self, path: &Path, cx: &mut Context<Self>) -> Option<Div> {
        self
            .undo_note
            .as_ref()
            .filter(|undo| undo.path.as_path() == path)
            .map(|undo| {
                let snippet = undo
                    .note
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted)
                    .px_4()
                    .py_2()
                    .child(Icon::new(IconName::Info).text_color(cx.theme().muted_foreground))
                    .child(
                        Label::new(format!("Note deleted: “{snippet}”"))
                            .text_sm()
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        Button::new("undo-delete-note")
                            .outline()
                            .compact()
                            .label("Undo")
                            .on_click(cx.listener(|this, _, _, cx| this.undo_delete_note(cx))),
                    )
            })
    }

    pub(crate) fn meeting_summary_undo_banner(&mut self, path: &Path, cx: &mut Context<Self>) -> Option<Div> {
        self
            .undo_summary
            .as_ref()
            .filter(|undo| undo.path.as_path() == path)
            .map(|_| {
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted)
                    .px_4()
                    .py_2()
                    .child(Icon::new(IconName::Info).text_color(cx.theme().muted_foreground))
                    .child(
                        Label::new("The previous summary was replaced.")
                            .text_sm()
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        Button::new("undo-replace-summary")
                            .outline()
                            .compact()
                            .label("Undo")
                            .on_click(cx.listener(|this, _, _, cx| this.undo_summary_replace(cx))),
                    )
            })
    }
}
