use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;
use tenca::tr;

pub(crate) fn meeting_context_menu(
    entry: session::Entry,
    delete_disabled: bool,
    weak: WeakEntity<Tenca>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _window, _cx| {
        let open_entry = entry.clone();
        let open_weak = weak.clone();
        let rename_entry = entry.clone();
        let rename_weak = weak.clone();
        let reveal_path = entry.path.clone();
        let copy_path = entry.path.clone();
        let delete_entry = entry.clone();
        let delete_weak = weak.clone();
        menu.item(
            PopupMenuItem::new(tr!("Open"))
                .icon(IconName::FileText)
                .on_click(move |_, window, cx| {
                    let entry = open_entry.clone();
                    let _ = open_weak.update(cx, |this, cx| this.open(entry, window, cx));
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new(tr!("Rename"))
                .icon(IconName::Pencil)
                .on_click(move |_, window, cx| {
                    let entry = rename_entry.clone();
                    let _ = rename_weak.update(cx, |this, cx| {
                        this.rename_entry(entry, window, cx);
                    });
                }),
        )
        .item(
            PopupMenuItem::new(reveal_label())
                .icon(IconName::FolderOpen)
                .on_click(move |_, _, _| platform::reveal(&reveal_path)),
        )
        .item(
            PopupMenuItem::new(tr!("Copy"))
                .icon(IconName::Copy)
                .on_click(move |_, _, _| {
                    if let Ok(text) = std::fs::read_to_string(&copy_path) {
                        let _ = platform::copy(&text);
                    }
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new(tr!("Delete"))
                .icon(IconName::Trash)
                .danger()
                .disabled(delete_disabled)
                .on_click(move |_, window, cx| {
                    let entry = delete_entry.clone();
                    let _ = delete_weak.update(cx, |this, cx| {
                        this.request_delete_entry(entry, window, cx);
                    });
                }),
        )
    }
}

pub(crate) fn sidebar_library_row(
    entry: &session::Entry,
    active: bool,
    cx: &mut Context<Tenca>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let primary = cx.theme().primary;
    let foreground = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let title = title_of(entry);
    let date = when(&entry.name);
    let mut button = Button::new(format!("recent-{}", entry.name))
        .accessibility_id(format!("recent-meeting-{}", entry.name))
        .ghost()
        .w_full()
        .h(px(52.))
        .px_2()
        .rounded(concentric(6., 8.))
        .selected(active)
        .accessibility_label(title.clone())
        .on_click(on_click);
    if active {
        button = button.bg(primary.opacity(0.09));
    }
    button.child(
        div()
            .h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .h(px(30.))
                    .flex_shrink_0()
                    .rounded_md()
                    .bg(if active {
                        primary.opacity(0.12)
                    } else {
                        cx.theme().secondary
                    })
                    .child(
                        Icon::new(IconName::FileText)
                            .size(px(15.))
                            .text_color(if active { primary } else { muted }),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(1.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        Label::new(title)
                            .text_sm()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(foreground)
                            .truncate(),
                    )
                    .child(
                        Label::new(date)
                            .text_xs()
                            .text_color(muted)
                            .truncate(),
                    ),
            ),
    )
}

pub(crate) fn line_row(
    id: String,
    channel: usize,
    speaker: Option<usize>,
    at: f64,
    text: &str,
    active: bool,
    cx: &mut App,
    focus: Option<FocusHandle>,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
) -> impl IntoElement {
    let who = meeting::speaker_label(channel, speaker);
    let row_bg = if active {
        cx.theme().primary.opacity(0.08)
    } else {
        cx.theme().background
    };
    let time_color = if active {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut row = div()
        .id(id)
        .h_flex()
        .items_start()
        .gap_3()
        .w_full()
        .mx(px(-8.))
        .px(px(8.))
        .py(px(6.))
        .rounded_md()
        .bg(row_bg);
    if let (Some(focus), Some(on_click)) = (focus, on_click) {
        row = row
            .track_focus(&focus)
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(|style| style.bg(cx.theme().muted.opacity(0.6)))
            .hover(|style| style.bg(cx.theme().muted.opacity(0.5)))
            .on_click(on_click);
    }
    row.child(
        div().w(px(44.)).flex_shrink_0().child(
            Label::new(clock(at))
                .selectable(true)
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(time_color),
        ),
    )
    .child(
        div().w(px(44.)).flex_shrink_0().child(
            Label::new(who)
                .selectable(true)
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(cx.theme().muted_foreground),
        ),
    )
    .child(
        div().flex_1().min_w_0().child(
            Label::new(text.to_string())
                .selectable(true)
                .text_base()
                .line_height(rems(1.5)),
        ),
    )
}

pub(crate) fn live_note_row(
    id: String,
    index: usize,
    note: &Note,
    cx: &mut Context<Tenca>,
) -> impl IntoElement {
    let edit_text = note.text.clone();
    div()
        .id(id)
        .v_flex()
        .gap(px(2.))
        .w_full()
        .py(px(4.))
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_1()
                .child(
                    Label::new(clock(note.at))
                        .selectable(true)
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().muted_foreground),
                )
                .child(div().flex_1())
                .child(
                    Button::new(format!("live-note-edit-{index}"))
                        .accessibility_id(format!("live-note-edit-{index}"))
                        .ghost()
                        .compact()
                        .icon(IconName::SquarePen)
                        .tooltip(tr!("Edit note"))
                        .accessibility_label(tr!("Edit note"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.begin_note_edit(
                                index,
                                edit_text.clone(),
                                true,
                                None,
                                window,
                                cx,
                            )
                        })),
                )
                .child(
                    Button::new(format!("live-note-delete-{index}"))
                        .accessibility_id(format!("live-note-delete-{index}"))
                        .custom(danger_ghost(cx))
                        .compact()
                        .icon(IconName::Trash)
                        .tooltip(tr!("Delete note"))
                        .accessibility_label(tr!("Delete note"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.request_delete_live_note(index, cx)
                        })),
                ),
        )
        .child(
            Label::new(note.text.clone())
                .selectable(true)
                .text_sm()
                .line_height(rems(1.4)),
        )
}

pub(crate) fn live_note_edit_row(
    index: usize,
    at: f64,
    input: &Entity<TextareaState>,
    cx: &mut Context<Tenca>,
) -> impl IntoElement {
    div()
        .id(format!("live-note-edit-{index}"))
        .v_flex()
        .gap_2()
        .w_full()
        .py(px(4.))
        .child(
            Label::new(clock(at))
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground),
        )
        .child(Textarea::new(input).aria_label(tr!("Note text")).w_full())
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new(format!("live-note-save-{index}"))
                        .accessibility_id(format!("live-note-save-{index}"))
                        .primary()
                        .compact()
                        .icon(IconName::Check)
                        .label(tr!("Save note"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.save_live_note(index, cx)
                        })),
                )
                .child(
                    Button::new(format!("live-note-cancel-{index}"))
                        .accessibility_id(format!("live-note-cancel-{index}"))
                        .ghost()
                        .compact()
                        .icon(IconName::X)
                        .label(tr!("Cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_note_edit();
                            cx.notify();
                        })),
                ),
        )
}

pub(crate) fn saved_note_row(
    id: String,
    index: usize,
    note: &Note,
    path: &Path,
    cx: &mut Context<Tenca>,
) -> impl IntoElement {
    let jump_at = note.at;
    let edit_path = path.to_path_buf();
    let delete_path = path.to_path_buf();
    div()
        .id(id)
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .py(px(6.))
        .px(px(8.))
        .mx(px(-8.))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(cx.theme().muted.opacity(0.35)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.jump_to_note_time(jump_at, cx)
        }))
        .child(
            Button::new(format!("note-jump-{index}"))
                .accessibility_id(format!("note-jump-{index}"))
                .ghost()
                .compact()
                .label(clock(note.at))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.jump_to_note_time(jump_at, cx)
                })),
        )
        .child(
            div().flex_1().min_w_0().child(
                Label::new(note.text.clone())
                    .selectable(true)
                    .text_base()
                    .line_height(rems(1.5)),
            ),
        )
        .child(
            Button::new(format!("note-edit-{index}"))
                .accessibility_id(format!("note-edit-{index}"))
                .ghost()
                .compact()
                .icon(IconName::SquarePen)
                .label(tr!("Edit"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let text = this
                        .viewing
                        .as_ref()
                        .and_then(|open| open.meeting.notes.get(index))
                        .map(|note| note.text.clone())
                        .unwrap_or_default();
                    this.begin_note_edit(
                        index,
                        text,
                        false,
                        Some(edit_path.clone()),
                        window,
                        cx,
                    );
                })),
        )
        .child(
            Button::new(format!("note-delete-{index}"))
                .accessibility_id(format!("note-delete-{index}"))
                .custom(danger_ghost(cx))
                .compact()
                .icon(IconName::Trash)
                .label(tr!("Delete"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_delete_note(&delete_path, index, cx)
                })),
        )
}
