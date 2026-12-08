#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct RecordChange {
    pub tables: Vec<String>,
    pub conversation_ids: Vec<String>,
    pub list_touched: bool,
}

#[uniffi::export(with_foreign)]
pub trait RecordObserver: Send + Sync {
    fn changed(&self, change: RecordChange);
}

impl RecordChange {
    pub(crate) fn of(tables: &[&str]) -> Self {
        Self {
            tables: tables.iter().map(|table| table.to_string()).collect(),
            conversation_ids: Vec::new(),
            list_touched: false,
        }
    }

    pub(crate) fn conversation(mut self, id: &str) -> Self {
        if !self.conversation_ids.iter().any(|held| held == id) {
            self.conversation_ids.push(id.to_string());
        }
        self
    }

    pub(crate) fn conversations<'a>(self, ids: impl IntoIterator<Item = &'a str>) -> Self {
        ids.into_iter()
            .fold(self, |change, id| change.conversation(id))
    }

    pub(crate) fn listed(mut self, touched: bool) -> Self {
        self.list_touched = touched;
        self
    }
}
