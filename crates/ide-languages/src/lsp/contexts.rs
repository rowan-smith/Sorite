//! Which build of a file a server answers for, where it loads the file in
//! several (P4-037, [`DocumentContexts`]): the server is asked once per open
//! document which builds the file is in, and every request about it then
//! names the chosen one. The host never invents a build: what is sent is
//! the server's own entry, unchanged.

use serde_json::Value;

use super::DocumentContexts;

/// Largest entry sent back with a request.
const MAX_ENTRY: usize = 16 * 1024;

/// Where one open document stands.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The question in flight.
    asking: Option<u64>,
    /// The answer: the entry to name, or `Some(None)` when the file is not
    /// in the wanted build (the server's default then answers).
    chosen: Option<Option<Value>>,
}

impl State {
    /// The question was sent as `tag`, or could not be sent.
    pub(super) fn asked(&mut self, tag: Option<u64>) {
        self.asking = tag;
        if tag.is_none() && self.chosen.is_none() {
            self.chosen = Some(None);
        }
    }

    pub(super) fn waits_for(&self, tag: u64) -> bool {
        self.asking == Some(tag)
    }

    /// Keep the wanted entry of `answer`. Whether it is another than before
    /// (also for the first answer).
    pub(super) fn answered(&mut self, contexts: &DocumentContexts, answer: Option<&Value>) -> bool {
        self.asking = None;
        let entry = answer
            .and_then(|a| a.get(&contexts.items))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|i| i.get(&contexts.label).and_then(Value::as_str) == Some(&contexts.wanted))
            .filter(|i| i.to_string().len() <= MAX_ENTRY)
            .cloned();
        let changed = self.chosen.as_ref() != Some(&entry);
        self.chosen = Some(entry);
        changed
    }

    /// Whether the document is in the wanted build, once known.
    pub(super) fn placed(&self) -> Option<bool> {
        self.chosen.as_ref().map(Option::is_some)
    }

    /// Name the build in `params`; `false` while it is not known.
    pub(super) fn add_to(&self, contexts: &DocumentContexts, params: &mut Value) -> bool {
        let Some(chosen) = &self.chosen else {
            return false;
        };
        if let Some(entry) = chosen
            && let Some(document) = params
                .get_mut("textDocument")
                .and_then(Value::as_object_mut)
        {
            document.insert(contexts.member.clone(), entry.clone());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_document_is_answered_for_the_wanted_build_or_the_default() {
        let contexts = DocumentContexts {
            list: "list".into(),
            parameter: "document".into(),
            items: "items".into(),
            label: "name".into(),
            member: "build".into(),
            wanted: "App (two)".into(),
        };
        let mut state = State::default();
        let mut params = json!({ "textDocument": { "uri": "file:///a" } });
        assert!(!state.add_to(&contexts, &mut params), "not known yet");
        state.asked(Some(3));
        assert!(state.waits_for(3) && !state.waits_for(2));
        let two = json!({ "name": "App (two)", "id": 2 });
        let answer = json!({ "items": [{ "name": "App (one)" }, two] });
        assert!(state.answered(&contexts, Some(&answer)));
        assert_eq!(state.placed(), Some(true));
        assert!(state.add_to(&contexts, &mut params));
        assert_eq!(params["textDocument"]["build"], two);
        assert!(!state.answered(&contexts, Some(&answer)), "the same again");

        // Not in that build, or an answer that says nothing: the default.
        for answer in [Some(json!({ "items": [] })), Some(json!(7)), None] {
            let mut state = State::default();
            state.answered(&contexts, answer.as_ref());
            assert_eq!(state.placed(), Some(false));
            let mut params = json!({ "textDocument": { "uri": "file:///a" } });
            assert!(state.add_to(&contexts, &mut params));
            assert!(params["textDocument"].get("build").is_none());
        }
        // Requests without a document (workspace symbols) are left alone.
        let mut params = json!({ "query": "x" });
        assert!(state.add_to(&contexts, &mut params));
        assert_eq!(params, json!({ "query": "x" }));
    }
}
