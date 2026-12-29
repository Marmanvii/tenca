use crate::app::prelude::*;

pub(crate) struct EngineModelList {
    input: Entity<InputState>,
    models: Vec<ModelInfo>,
    items: Vec<usize>,
    selected: Option<IndexPath>,
}

impl EngineModelList {
    pub(crate) fn new(input: Entity<InputState>, models: Vec<ModelInfo>) -> Self {
        let items = (0..models.len()).collect();
        Self {
            input,
            models,
            items,
            selected: None,
        }
    }

    fn model(&self, ix: IndexPath) -> Option<&ModelInfo> {
        self.items
            .get(ix.row)
            .and_then(|index| self.models.get(*index))
    }
}

impl ListDelegate for EngineModelList {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        let needle = query.trim().to_lowercase();
        self.items = self
            .models
            .iter()
            .enumerate()
            .filter(|(_, model)| {
                needle.is_empty()
                    || model.id.to_lowercase().contains(&needle)
                    || model.label.to_lowercase().contains(&needle)
                    || model.tags.iter().any(|tag| tag.to_lowercase().contains(&needle))
            })
            .map(|(index, _)| index)
            .collect();
        self.selected = None;
        cx.notify();
        Task::ready(())
    }

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.items.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let model = self.model(ix)?;
        let label = if model.label.is_empty() {
            model.id.clone()
        } else {
            model.label.clone()
        };
        Some(
            ListItem::new(ix.row)
                .accessibility_label(label.clone())
                .child(Label::new(label).text_sm()),
        )
    }

    fn item_accessibility_label(&self, ix: IndexPath, _cx: &App) -> Option<SharedString> {
        let model = self.model(ix)?;
        Some(
            if model.label.is_empty() {
                model.id.clone()
            } else {
                model.label.clone()
            }
            .into(),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }

    fn confirm(
        &mut self,
        _secondary: bool,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        let Some(model) = self.selected.and_then(|ix| self.model(ix)).cloned() else {
            return;
        };
        self.input.update(cx, |input, cx| {
            input.replace_all(model.id, window, cx);
        });
    }
}
