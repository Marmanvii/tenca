use crate::app::prelude::*;
use crate::app::views::banners::toast_palette;
use crate::app::views::{outline_button, toast_close_button};
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn meeting_delete_banner(
        &mut self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.confirm_delete {
            let delete_path = path.to_path_buf();
            let delete_blocked = self.summary_target.as_deref() == Some(path);
            let (accent, fill, icon_color) = toast_palette(NoticeKind::Error, cx);
            Some(
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(accent.opacity(0.40))
                    .bg(fill)
                    .shadow_sm()
                    .pl(px(16.))
                    .pr(px(10.))
                    .py_2()
                    .child(Icon::new(IconName::CircleAlert).text_color(icon_color))
                    .child(
                        div().flex_1().min_w_0().child(
                            Label::new(tr!("Delete this meeting? Its markdown file and recording are removed from disk."))
                                .text_sm(),
                        ),
                    )
                    .child(
                        Button::new("confirm-delete")
                            .danger()
                            .compact()
                            .icon(IconName::Trash)
                            .label(tr!("Delete"))
                            .disabled(delete_blocked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_meeting(&delete_path, cx)
                            })),
                    )
                    .child(toast_close_button("confirm-delete".to_string(), cx)),
            )
        } else {
            None
        }
    }

    pub(crate) fn meeting_audio_delete_banner(
        &mut self,
        path: &Path,
        has_audio: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.confirm_audio_delete && has_audio && !self.confirm_delete {
            let audio_meeting = path.to_path_buf();
            let (accent, fill, icon_color) = toast_palette(NoticeKind::Error, cx);
            Some(
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(accent.opacity(0.40))
                    .bg(fill)
                    .shadow_sm()
                    .pl(px(16.))
                    .pr(px(10.))
                    .py_2()
                    .child(Icon::new(IconName::CircleAlert).text_color(icon_color))
                    .child(
                        div().flex_1().min_w_0().child(
                            Label::new(tr!("Delete the meeting audio? The transcript, notes, summary and markdown stay."))
                                .text_sm(),
                        ),
                    )
                    .child(
                        Button::new("confirm-delete-audio")
                            .danger()
                            .compact()
                            .icon(IconName::Trash)
                            .label(tr!("Delete audio"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_audio(&audio_meeting, cx)
                            })),
                    )
                    .child(toast_close_button("confirm-audio-delete".to_string(), cx)),
            )
        } else {
            None
        }
    }

    pub(crate) fn meeting_note_undo_banner(
        &mut self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        self.undo_note
            .as_ref()
            .filter(|undo| undo.path.as_path() == path)
            .map(|undo| {
                let snippet = undo
                    .note
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let key = format!("undo-note-{}", undo.id);
                let (accent, fill, icon_color) = toast_palette(NoticeKind::Info, cx);
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(accent.opacity(0.35))
                    .bg(fill)
                    .shadow_sm()
                    .pl(px(16.))
                    .pr(px(10.))
                    .py_2()
                    .child(Icon::new(IconName::Info).text_color(icon_color))
                    .child(
                        Label::new(tr!("Note deleted: \"{snippet}\"", snippet = snippet))
                            .text_sm()
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        outline_button("undo-delete-note")
                            .label(tr!("Undo"))
                            .on_click(cx.listener(|this, _, _, cx| this.undo_delete_note(cx))),
                    )
                    .child(toast_close_button(key, cx))
            })
    }

    pub(crate) fn meeting_summary_undo_banner(
        &mut self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        self.undo_summary
            .as_ref()
            .filter(|undo| undo.path.as_path() == path)
            .map(|undo| {
                let key = format!("undo-summary-{}", undo.id);
                let (accent, fill, icon_color) = toast_palette(NoticeKind::Info, cx);
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(accent.opacity(0.35))
                    .bg(fill)
                    .shadow_sm()
                    .pl(px(16.))
                    .pr(px(10.))
                    .py_2()
                    .child(Icon::new(IconName::Info).text_color(icon_color))
                    .child(
                        Label::new(tr!("The previous summary was replaced."))
                            .text_sm()
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        outline_button("undo-replace-summary")
                            .label(tr!("Undo"))
                            .on_click(cx.listener(|this, _, _, cx| this.undo_summary_replace(cx))),
                    )
                    .child(toast_close_button(key, cx))
            })
    }
}
