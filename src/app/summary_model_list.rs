use crate::app::prelude::*;
use crate::app::Tenca;

pub(crate) struct SummaryModelList {
    input: Entity<InputState>,
    models: Vec<String>,
    items: Vec<usize>,
    selected: Option<IndexPath>,
    loading: bool,
    query: String,
}

impl SummaryModelList {
    pub(crate) fn new(input: Entity<InputState>) -> Self {
        Self {
            input,
            models: Vec::new(),
            items: Vec::new(),
            selected: None,
            loading: false,
            query: String::new(),
        }
    }

    pub(crate) fn set_models(&mut self, models: Vec<String>) {
        self.models = models;
        self.selected = None;
        self.refilter();
    }

    pub(crate) fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
    }

    fn refilter(&mut self) {
        let query = self.query.clone();
        let items = self
            .models
            .iter()
            .enumerate()
            .filter(|(_, model)| query.is_empty() || model.to_lowercase().contains(&query))
            .map(|(index, _)| index)
            .collect();
        self.items = items;
    }

    fn model(&self, ix: IndexPath) -> Option<&String> {
        self.items
            .get(ix.row)
            .and_then(|index| self.models.get(*index))
    }
}

impl ListDelegate for SummaryModelList {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.trim().to_lowercase();
        self.selected = None;
        self.refilter();
        cx.notify();
        Task::ready(())
    }

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.items.len()
    }

    fn loading(&self, _cx: &App) -> bool {
        self.loading
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let model = self.model(ix)?.clone();
        Some(
            ListItem::new(ix.row)
                .accessibility_label(model.clone())
                .child(Label::new(model).text_sm()),
        )
    }

    fn item_accessibility_label(&self, ix: IndexPath, _cx: &App) -> Option<SharedString> {
        self.model(ix).cloned().map(Into::into)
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
            input.replace_all(model, window, cx);
        });
    }
}

impl Tenca {
    pub(crate) fn refresh_summary_models(&mut self, cx: &mut Context<Self>) {
        let base = self.config.summary.base_url.trim().to_string();
        let key = self.config.summary.api_key.trim().to_string();
        if base.is_empty() {
            self.summary_models_generation = self.summary_models_generation.wrapping_add(1);
            self.summary_models_key = None;
            self.summary_models_loading = false;
            self.summary_models_loaded = false;
            self.summary_model_list.update(cx, |list, cx| {
                list.delegate_mut().set_loading(false);
                list.delegate_mut().set_models(Vec::new());
                cx.notify();
            });
            return;
        }

        let request_key = (base.clone(), key.clone());
        if self.summary_models_key.as_ref() == Some(&request_key)
            && (self.summary_models_loading || self.summary_models_loaded)
        {
            return;
        }

        self.summary_models_generation = self.summary_models_generation.wrapping_add(1);
        let generation = self.summary_models_generation;
        self.summary_models_key = Some(request_key);
        self.summary_models_loading = true;
        self.summary_models_loaded = false;
        self.summary_model_list.update(cx, |list, cx| {
            list.delegate_mut().set_loading(true);
            cx.notify();
        });

        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            let result = cx
                .background_executor()
                .spawn(async move { tenca::llm::list_models(&base, &key) })
                .await;
            let _ = this.update(&mut cx, |this, cx| {
                if this.summary_models_generation != generation {
                    return;
                }
                this.summary_models_loading = false;
                match result {
                    Ok(models) => {
                        this.summary_models_loaded = true;
                        this.summary_model_list.update(cx, |list, cx| {
                            list.delegate_mut().set_loading(false);
                            list.delegate_mut().set_models(models);
                            cx.notify();
                        });
                    }
                    Err(_) => {
                        this.summary_model_list.update(cx, |list, cx| {
                            list.delegate_mut().set_loading(false);
                            cx.notify();
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
