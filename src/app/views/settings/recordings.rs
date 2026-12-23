use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;

impl Tenca {
    pub(crate) fn settings_recordings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let folder = session::directory();
        let folder_label = folder.display().to_string();
        settings_surface(cx)
                    .child(settings_group_heading(
                        "Meeting folder",
                        "One markdown file per meeting, named by start time. Audio is saved beside it.",
                        cx,
                    ))
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_3()
                            .w_full()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().background)
                                    .px_3()
                                    .py_2()
                                    .child(
                                        Label::new(folder_label)
                                            .text_sm()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_color(cx.theme().foreground),
                                    ),
                            )
                            .child(
                                Button::new("reveal-folder")
                                    .outline()
                                    .compact()
                                    .icon(IconName::FolderOpen)
                                    .label("Reveal")
                                    .on_click(move |_, _, _| {
                                        let _ = std::fs::create_dir_all(&folder);
                                        platform::open(&folder);
                                    }),
                            ),
                    )
                    .into_any_element()
    }
}
