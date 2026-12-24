//! Embedded regions served by analysers (ADR 0096, P4-023).
//!
//! A host document whose language has a `literals` provider hands its
//! codec to the syntax worker, which finds annotated regions after each
//! parse. Each region whose target language has an analyser becomes a
//! virtual document for that analyser: an [`Call::AnalyseRegion`] job on
//! the analyser's own worker, under the same deadlines, limits and
//! failure counting as a real document. Its diagnostics are mapped back
//! through the region's source map; one inside an interpolation
//! placeholder is dropped.
//!
//! A virtual document is never a document of its own: it has no id, is
//! never sent to a language server, an AI provider or a share, and so
//! inherits every restriction of its host (amendment 9).

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use ide_languages::analysis::{AnalysisResult, CompletionItem, DiagnosticSeverity};
use ide_languages::embedded::EmbeddedRegion;
use ide_languages::provider::{ProviderId, ProviderRole};
use ide_languages::{LanguageId, LiteralsSpec, RegionSet};

use super::{
    Call, FormatFailure, FormatReport, FormatReportKind, Job, SkippedSpan, Stamp, settings_hash,
};
use crate::Ide;
use crate::config::AnalysisPreference;
use crate::documents::{DiagnosticsFreshness, DocumentDiagnostic, DocumentId, Severity};
use ide_languages::analysis::{FormatOptions, FormatOutcome};
use ide_languages::embedded::{
    Affinity, HostLiteral, default_placeholder, edit_to_host, edits_to_host,
};

/// Regions analysed per host document; the rest are only listed.
pub const MAX_ANALYSED_REGIONS: usize = 64;
/// Regions analysed across all open documents.
pub const MAX_ANALYSED_REGIONS_TOTAL: usize = 256;
/// Completion items of one region answer that are checked against the
/// literal and offered (each check decodes the literal once).
pub const MAX_REGION_COMPLETIONS: usize = 200;

/// Symbols kept from all regions of one document (P4-023).
pub const MAX_EMBEDDED_SYMBOLS: usize = 1000;

/// A symbol of an embedded region's outline, in host chars. How it nests
/// under the host's own symbols is the frontend's choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedSymbol {
    /// The region's language (`sql`).
    pub language: String,
    /// The region's index in its set.
    pub region: u32,
    /// The symbol, with host char ranges and its depth inside the region.
    pub entry: crate::semantics::OutlineEntry,
}

/// A finished analysis of one region.
#[derive(Debug)]
pub(crate) struct RegionAnswer {
    pub doc: DocumentId,
    pub index: u32,
    pub provider: ProviderId,
    pub stamp: Stamp,
    pub text: Arc<str>,
    pub result: Arc<AnalysisResult>,
}

#[derive(Debug)]
struct RegionResult {
    stamp: Stamp,
    source: String,
    result: Arc<AnalysisResult>,
}

#[derive(Debug)]
struct Host {
    /// The literals provider bound, and the generation it was bound with.
    literals: ProviderId,
    generation: u64,
    set: Option<Arc<RegionSet>>,
    /// The set revision whose regions were posted.
    posted: Option<u64>,
    results: BTreeMap<u32, RegionResult>,
    /// Diagnostic sources this host's embedded diagnostics were published
    /// under.
    published: Vec<String>,
    /// Regions not analysed because of the per-document or total limit.
    unanalysed: usize,
    /// Analysers the posted regions use.
    analysers: Vec<ProviderId>,
    /// The analysers the regions had when they were posted, posted or not
    /// (EM-008: a change means an embedded language came or went).
    available: Vec<ProviderId>,
    /// The last region formatting that was used.
    format_report: Option<FormatReport>,
}

#[derive(Debug, Default)]
pub(crate) struct EmbeddedState {
    hosts: HashMap<DocumentId, Host>,
    next_generation: u64,
    pub(super) answers: Vec<RegionAnswer>,
}

impl EmbeddedState {
    /// Analysers some host's regions use (kept running).
    pub(super) fn providers_in_use(&self) -> Vec<ProviderId> {
        self.hosts
            .values()
            .flat_map(|h| h.analysers.iter().cloned())
            .collect()
    }

    /// The syntax worker was restarted for `doc`: bind its literals again.
    pub(crate) fn forget(&mut self, doc: DocumentId) {
        self.hosts.remove(&doc);
    }
}

/// How embedded regions stand for a host document (tests, status).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedStatus {
    pub literals: String,
    /// The regions found at the newest parsed revision.
    pub regions: Option<Arc<RegionSet>>,
    /// Regions with an analysis for the current text.
    pub analysed: usize,
    /// Regions over the analysis limits.
    pub unanalysed: usize,
}

impl Ide {
    /// The literals provider bound to `id`'s language: built in, with a
    /// codec.
    fn literals_binding(
        &self,
        id: DocumentId,
    ) -> Option<(ProviderId, Arc<dyn ide_languages::embedded::LiteralCodec>)> {
        let doc = self.documents.get(&id)?;
        let provider = self
            .languages
            .get(&doc.language)?
            .providers
            .get(ProviderRole::Literals)?;
        let found = self
            .providers
            .get(provider)
            .filter(|p| p.roles().contains(&ProviderRole::Literals))
            .filter(|p| p.origin() == ide_contracts::Origin::BuiltIn)?;
        Some((provider.clone(), found.literal_codec()?))
    }

    /// The analyser for regions of `language`, if one is bound and not
    /// turned off by the language's preference.
    fn region_analyser(&self, language: &LanguageId) -> Option<ProviderId> {
        if self.analysis_preference(language) == AnalysisPreference::Server {
            return None;
        }
        let provider = self
            .languages
            .get(language)?
            .providers
            .get(ProviderRole::Analysis)?;
        self.providers
            .get(provider)
            .filter(|p| p.roles().contains(&ProviderRole::Analysis))
            .filter(|p| p.origin() == ide_contracts::Origin::BuiltIn)?;
        Some(provider.clone())
    }

    /// The analyser's settings for a region: its language's, with the
    /// region's dialect (from its annotation) as the `dialect` setting and
    /// the host document's language as `host_language`.
    fn region_settings(
        &self,
        host: DocumentId,
        provider: &ProviderId,
        region: &EmbeddedRegion,
    ) -> Vec<(String, String)> {
        let mut settings = self.analysis_settings(provider, &region.target.language);
        if let Some(doc) = self.documents.get(&host) {
            settings.retain(|(k, _)| k != "host_language");
            settings.push(("host_language".into(), doc.language.as_str().to_owned()));
        }
        if let Some(dialect) = &region.target.dialect {
            settings.retain(|(k, _)| k != "dialect");
            settings.push(("dialect".into(), dialect.clone()));
        }
        settings.sort();
        settings
    }

    /// Bind literals providers to open documents, and post regions that
    /// changed. Called by the analysis tick before the subsystem steps.
    pub(super) fn embedded_tick(&mut self) {
        let closed: Vec<DocumentId> = self
            .analysis
            .format_notices
            .keys()
            .filter(|id| !self.documents.contains_key(id))
            .copied()
            .collect();
        for id in closed {
            self.analysis.format_notices.remove(&id);
        }
        // Hosts that closed or lost their binding.
        let hosts: Vec<(DocumentId, ProviderId)> = self
            .analysis
            .embedded
            .hosts
            .iter()
            .map(|(id, h)| (*id, h.literals.clone()))
            .collect();
        for (id, literals) in hosts {
            let bound = self.literals_binding(id).map(|(p, _)| p);
            if bound.as_ref() != Some(&literals) {
                if self.documents.contains_key(&id) {
                    self.syntax.set_literals(id.0, None);
                }
                self.embedded_unpublish(id);
                self.analysis.embedded.hosts.remove(&id);
            }
        }
        // Hosts whose regions' analysers changed (an embedded language's
        // extension was disabled or enabled, EM-008): their results go
        // and the regions are posted again to whoever analyses them now.
        let posted: Vec<DocumentId> = self
            .analysis
            .embedded
            .hosts
            .iter()
            .filter(|(_, h)| h.posted.is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in posted {
            let host = &self.analysis.embedded.hosts[&id];
            let Some(set) = host.set.clone() else {
                continue;
            };
            let mut now: Vec<ProviderId> = Vec::new();
            for region in &set.regions {
                if let Some(p) = self.region_analyser(&region.target.language)
                    && !now.contains(&p)
                {
                    now.push(p);
                }
            }
            now.sort();
            if host.available != now {
                self.embedded_unpublish(id);
                if let Some(host) = self.analysis.embedded.hosts.get_mut(&id) {
                    host.posted = None;
                }
            }
        }
        // New hosts.
        let ids: Vec<DocumentId> = self.documents.keys().copied().collect();
        for id in ids {
            if self.analysis.embedded.hosts.contains_key(&id)
                || self.documents[&id].syntax.is_none()
            {
                continue;
            }
            let Some((literals, codec)) = self.literals_binding(id) else {
                continue;
            };
            let state = &mut self.analysis.embedded;
            state.next_generation += 1;
            let generation = state.next_generation;
            state.hosts.insert(
                id,
                Host {
                    literals: literals.clone(),
                    generation,
                    set: None,
                    posted: None,
                    results: BTreeMap::new(),
                    published: Vec::new(),
                    unanalysed: 0,
                    analysers: Vec::new(),
                    available: Vec::new(),
                    format_report: None,
                },
            );
            self.syntax.set_literals(
                id.0,
                Some(LiteralsSpec {
                    codec,
                    contributor: literals.to_string(),
                    activation: generation,
                }),
            );
        }
        // Post the regions of sets that match their document's text.
        let mut budget = MAX_ANALYSED_REGIONS_TOTAL;
        let ids: Vec<DocumentId> = self.analysis.embedded.hosts.keys().copied().collect();
        for id in ids {
            let Some(doc) = self.documents.get(&id) else {
                continue;
            };
            let revision = doc.revision().0;
            let host = &self.analysis.embedded.hosts[&id];
            let Some(set) = host.set.clone().filter(|s| s.revision == revision) else {
                continue;
            };
            if host.posted == Some(revision) {
                budget = budget.saturating_sub(host.results.len());
                continue;
            }
            let mut unanalysed = 0;
            let mut posted = 0;
            let mut analysers: Vec<ProviderId> = Vec::new();
            let mut available: Vec<ProviderId> = Vec::new();
            for (index, region) in set.regions.iter().enumerate() {
                let Some(provider) = self.region_analyser(&region.target.language) else {
                    continue;
                };
                if !available.contains(&provider) {
                    available.push(provider.clone());
                }
                if posted >= MAX_ANALYSED_REGIONS || budget == 0 {
                    unanalysed += 1;
                    continue;
                }
                let providers = &self.providers;
                if !self.analysis.activate(
                    &provider,
                    || providers.get(&provider).and_then(|p| p.analyser()),
                    &self.waker,
                ) {
                    continue;
                }
                let job = Job {
                    doc: id,
                    revision,
                    language: region.target.language.clone(),
                    text: Arc::from(region.text.as_str()),
                    settings: self.region_settings(id, &provider, region),
                    call: Call::AnalyseRegion {
                        index: u32::try_from(index).unwrap_or(u32::MAX),
                    },
                };
                match self.analysis.post(&provider, job) {
                    Ok(()) => {
                        posted += 1;
                        budget -= 1;
                        if !analysers.contains(&provider) {
                            analysers.push(provider.clone());
                        }
                    }
                    Err(why) => log::debug!("embedded region of document {}: {why}", id.0),
                }
            }
            if let Some(host) = self.analysis.embedded.hosts.get_mut(&id) {
                host.posted = Some(revision);
                host.unanalysed = unanalysed;
                host.analysers = analysers;
                available.sort();
                host.available = available;
                // Regions that no longer exist lose their results.
                host.results
                    .retain(|index, _| (*index as usize) < set.regions.len());
            }
            if set.regions.is_empty() {
                self.embedded_publish(id);
            }
        }
    }

    /// Regions the syntax worker found for `id`.
    pub(crate) fn embedded_regions_arrived(&mut self, id: DocumentId, set: Arc<RegionSet>) {
        if let Some(host) = self.analysis.embedded.hosts.get_mut(&id)
            && set.regions.iter().all(|r| {
                r.provenance.contributor == host.literals.as_str()
                    && r.provenance.activation == host.generation
            })
            && host.set.as_ref().is_none_or(|s| s.revision <= set.revision)
        {
            host.set = Some(set);
        }
    }

    /// Use finished region analyses whose host text, region and stamp
    /// still hold; publish the host's embedded diagnostics.
    pub(super) fn embedded_answers(&mut self) {
        let answers = std::mem::take(&mut self.analysis.embedded.answers);
        let mut touched = Vec::new();
        for answer in answers {
            let Some(doc) = self.documents.get(&answer.doc) else {
                continue;
            };
            let revision = doc.revision().0;
            let Some(host) = self.analysis.embedded.hosts.get(&answer.doc) else {
                continue;
            };
            let Some(region) = host
                .set
                .as_ref()
                .filter(|s| s.revision == revision && answer.stamp.revision == revision)
                .and_then(|s| s.regions.get(answer.index as usize))
            else {
                continue;
            };
            if *region.text != *answer.text
                || self.region_analyser(&region.target.language).as_ref() != Some(&answer.provider)
            {
                continue;
            }
            let settings =
                settings_hash(&self.region_settings(answer.doc, &answer.provider, region));
            if self.analysis.stamp(&answer.provider, revision, settings) != Some(answer.stamp) {
                continue;
            }
            let source = format!(
                "{} (embedded)",
                self.analysis.source(&answer.provider).unwrap_or_default()
            );
            if let Some(host) = self.analysis.embedded.hosts.get_mut(&answer.doc) {
                host.results.insert(
                    answer.index,
                    RegionResult {
                        stamp: answer.stamp,
                        source,
                        result: answer.result,
                    },
                );
            }
            if !touched.contains(&answer.doc) {
                touched.push(answer.doc);
            }
        }
        for id in touched {
            self.embedded_publish(id);
        }
    }

    /// The outline symbols of `id`'s embedded regions for its current
    /// text, in host order, each mapped through its region's source map;
    /// a symbol whose range does not map is left out. At most
    /// [`MAX_EMBEDDED_SYMBOLS`].
    pub fn embedded_outline(&self, id: DocumentId) -> Vec<EmbeddedSymbol> {
        let (Some(doc), Some(host)) = (
            self.documents.get(&id),
            self.analysis.embedded.hosts.get(&id),
        ) else {
            return Vec::new();
        };
        let revision = doc.revision().0;
        let Some(set) = host.set.as_ref().filter(|s| s.revision == revision) else {
            return Vec::new();
        };
        let chars = |r: Range<usize>| doc.text.byte_to_char(r.start)..doc.text.byte_to_char(r.end);
        let mut out = Vec::new();
        for (index, result) in &host.results {
            if result.stamp.revision != revision {
                continue;
            }
            let Some(region) = set.regions.get(*index as usize) else {
                continue;
            };
            for item in &result.result.outline {
                if out.len() >= MAX_EMBEDDED_SYMBOLS {
                    return out;
                }
                let (Some(range), Some(selection)) = (
                    region.map.range_to_host_display(item.range.clone()),
                    region.map.range_to_host_display(item.selection.clone()),
                ) else {
                    continue;
                };
                if range.end > doc.text.len_bytes() || selection.end > doc.text.len_bytes() {
                    continue;
                }
                out.push(EmbeddedSymbol {
                    language: region.target.language.as_str().to_owned(),
                    region: *index,
                    entry: crate::semantics::OutlineEntry {
                        name: item.name.clone(),
                        detail: item.detail.clone(),
                        kind: item.kind,
                        range: chars(range),
                        selection: chars(selection),
                        depth: item.depth as usize,
                    },
                });
            }
        }
        out
    }

    /// The embedded diagnostics of `id` for its current text: each mapped
    /// through its region's source map; one whose range ends inside a
    /// placeholder is dropped.
    pub(crate) fn embedded_diagnostics(&self, id: DocumentId) -> Vec<DocumentDiagnostic> {
        let (Some(doc), Some(host)) = (
            self.documents.get(&id),
            self.analysis.embedded.hosts.get(&id),
        ) else {
            return Vec::new();
        };
        let revision = doc.revision().0;
        let Some(set) = host.set.as_ref().filter(|s| s.revision == revision) else {
            return Vec::new();
        };
        let inspections = self.inspections_for(&doc.path);
        let mut out = Vec::new();
        for (index, result) in &host.results {
            if result.stamp.revision != revision {
                continue;
            }
            let Some(region) = set.regions.get(*index as usize) else {
                continue;
            };
            for d in &result.result.diagnostics {
                let Some(bytes) = region.map.range_to_host_display(d.range.clone()) else {
                    continue;
                };
                if bytes.end > doc.text.len_bytes() {
                    continue;
                }
                let severity = match d.severity {
                    DiagnosticSeverity::Error => Severity::Error,
                    DiagnosticSeverity::Warning => Severity::Warning,
                    DiagnosticSeverity::Information => Severity::Information,
                    DiagnosticSeverity::Hint => Severity::Hint,
                };
                let Some(severity) = inspections.severity(
                    severity,
                    Some(&result.source),
                    d.code.as_deref(),
                    &doc.path,
                ) else {
                    continue;
                };
                out.push(DocumentDiagnostic {
                    range: doc.text.byte_to_char(bytes.start)..doc.text.byte_to_char(bytes.end),
                    severity,
                    message: format!("{} [{}]", d.message, region.target.language.as_str()),
                    source: Some(result.source.clone()),
                    code: d.code.clone(),
                    unnecessary: false,
                });
            }
        }
        out
    }

    /// Replace `id`'s published embedded diagnostics with the current
    /// ones.
    fn embedded_publish(&mut self, id: DocumentId) {
        let mine = self.embedded_diagnostics(id);
        let Some(host) = self.analysis.embedded.hosts.get_mut(&id) else {
            return;
        };
        let mut sources: Vec<String> = host.results.values().map(|r| r.source.clone()).collect();
        sources.sort();
        sources.dedup();
        let old_sources = std::mem::replace(&mut host.published, sources);
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let old = doc.diagnostics.clone();
        doc.diagnostics.retain(|d| {
            d.source
                .as_ref()
                .is_none_or(|s| !old_sources.contains(s) && !s.ends_with(" (embedded)"))
        });
        doc.diagnostics.extend(mine);
        if doc.service.is_none() && !doc.diagnostics.is_empty() {
            doc.diagnostics_freshness = DiagnosticsFreshness::Versioned {
                version: doc.lsp_version(),
                mapped: false,
            };
        }
        if doc.diagnostics != old {
            self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        }
    }

    /// Remove everything embedded analysis published for `id`.
    fn embedded_unpublish(&mut self, id: DocumentId) {
        if let Some(host) = self.analysis.embedded.hosts.get_mut(&id) {
            host.results.clear();
        }
        self.embedded_publish(id);
    }

    /// The region of `id` at char offset `at`, for the current text.
    fn region_at(&self, id: DocumentId, at: usize) -> Option<(u32, EmbeddedRegion)> {
        let doc = self.documents.get(&id)?;
        let byte = doc.text.char_to_byte(at.min(doc.text.len_chars()));
        let set = self
            .analysis
            .embedded
            .hosts
            .get(&id)?
            .set
            .clone()
            .filter(|s| s.revision == doc.revision().0)?;
        let index = set
            .regions
            .iter()
            .position(|r| r.host.start <= byte && byte <= r.host.end)?;
        Some((u32::try_from(index).ok()?, set.regions[index].clone()))
    }

    /// Ask the analyser of the embedded region at the caret for completion
    /// (ADR 0096): inside an annotated literal its own language answers.
    /// `false` when the caret is in no region, sits inside an escape or an
    /// interpolation, or the region's analyser offers no completion; the
    /// host's own completion is used then.
    pub(crate) fn request_embedded_completion(&mut self, id: DocumentId) -> bool {
        let Some(doc) = self.documents.get(&id) else {
            return false;
        };
        let caret = doc.selection.head;
        let byte = doc.text.char_to_byte(caret);
        let Some((index, region)) = self.region_at(id, caret) else {
            return false;
        };
        let Some(offset) = region.map.to_virtual(byte, Affinity::End).exact() else {
            return false;
        };
        let Some(provider) = self.region_analyser(&region.target.language) else {
            return false;
        };
        let providers = &self.providers;
        if !self.analysis.activate(
            &provider,
            || providers.get(&provider).and_then(|p| p.analyser()),
            &self.waker,
        ) || !self.analysis.info(&provider).is_some_and(|i| i.completion)
        {
            return false;
        }
        let job = Job {
            doc: id,
            revision: region.provenance.host_revision,
            language: region.target.language.clone(),
            text: Arc::from(region.text.as_str()),
            settings: self.region_settings(id, &provider, &region),
            call: Call::Complete {
                offset,
                region: Some(index),
            },
        };
        if let Some(host) = self.analysis.embedded.hosts.get_mut(&id)
            && !host.analysers.contains(&provider)
        {
            host.analysers.push(provider.clone());
        }
        if let Err(why) = self.analysis.post(&provider, job) {
            self.notices.push(crate::session::Notice::Info(why));
        }
        self.analysis.step(std::time::Instant::now());
        true
    }

    /// Use a region's completion answer: dropped unless the host text, the
    /// region, the caret and the analyser's stamp still hold. Each item's
    /// insertion is written into the literal through the host codec and
    /// validated like any region edit; items the literal cannot hold are
    /// left out.
    pub(super) fn embedded_completion_answer(
        &mut self,
        id: DocumentId,
        index: u32,
        stamp: Stamp,
        offset: usize,
        items: Vec<CompletionItem>,
    ) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let revision = doc.revision().0;
        if stamp.revision != revision || items.is_empty() {
            return;
        }
        let Some(region) = self
            .analysis
            .embedded
            .hosts
            .get(&id)
            .and_then(|h| h.set.clone())
            .filter(|s| s.revision == revision)
            .and_then(|s| s.regions.get(index as usize).cloned())
        else {
            return;
        };
        let caret = doc.selection.head;
        let caret_byte = doc.text.char_to_byte(caret);
        if region.map.to_virtual(caret_byte, Affinity::End).exact() != Some(offset)
            || !region.text.is_char_boundary(offset)
        {
            return;
        }
        let Some(provider) = self.region_analyser(&region.target.language) else {
            return;
        };
        let settings = settings_hash(&self.region_settings(id, &provider, &region));
        if self.analysis.stamp(&provider, revision, settings) != Some(stamp) {
            return;
        }
        let Some((_, codec)) = self.literals_binding(id) else {
            return;
        };
        // The word before the offset, in the region's own text.
        let word = region.text[..offset]
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
            .last()
            .map_or(offset, |(i, _)| i);
        let whole = doc.text.rope().to_string();
        let literal = HostLiteral {
            text: &whole,
            revision,
            literal: &region.literal,
            codec: &*codec,
            placeholder: &default_placeholder,
        };
        let mut anchor = None;
        let mut kept = Vec::new();
        for mut item in items.into_iter().take(MAX_REGION_COMPLETIONS) {
            let Ok((range, encoded)) = edit_to_host(&literal, &region, word..offset, &item.insert)
            else {
                continue;
            };
            if range.end != caret_byte || anchor.is_some_and(|a| a != range.start) {
                continue;
            }
            anchor = Some(range.start);
            item.insert = encoded;
            kept.push(super::structured_completion(item));
        }
        let Some(anchor) = anchor else {
            return;
        };
        let typed = caret - doc.text.byte_to_char(anchor);
        self.start_structured_completion(id, typed, false, kept);
    }

    /// Format the embedded region at char offset `at` of `id` with its
    /// language's analyser (ADR 0096 decision 4). The answer is written
    /// back through the host's literal codec, validated, as one undo
    /// step, and reported like document formatting.
    pub fn format_embedded_region(&mut self, id: DocumentId, at: usize) -> Result<(), String> {
        let (index, region) = self
            .region_at(id, at)
            .ok_or("there is no embedded region here")?;
        let provider = self
            .region_analyser(&region.target.language)
            .ok_or_else(|| format!("nothing formats {}", region.target.language.as_str()))?;
        let providers = &self.providers;
        if !self.analysis.activate(
            &provider,
            || providers.get(&provider).and_then(|p| p.analyser()),
            &self.waker,
        ) || !self.analysis.info(&provider).is_some_and(|i| i.formatting)
        {
            return Err(format!(
                "nothing formats {}",
                region.target.language.as_str()
            ));
        }
        let f = self.formatting_of(id)?;
        let job = Job {
            doc: id,
            revision: region.provenance.host_revision,
            language: region.target.language.clone(),
            text: Arc::from(region.text.as_str()),
            settings: self.region_settings(id, &provider, &region),
            call: Call::FormatRegion {
                index,
                options: FormatOptions {
                    tab_size: f.tab_size,
                    insert_spaces: f.insert_spaces,
                },
            },
        };
        if let Some(host) = self.analysis.embedded.hosts.get_mut(&id)
            && !host.analysers.contains(&provider)
        {
            host.analysers.push(provider.clone());
        }
        self.analysis.post(&provider, job)?;
        self.analysis.step(std::time::Instant::now());
        Ok(())
    }

    /// Use one region formatting answer: dropped with no notice unless the
    /// host text, the region and the analyser's stamp still hold; edits
    /// mapped into the literal and validated, all or nothing.
    pub(super) fn embedded_format_answer(
        &mut self,
        id: DocumentId,
        index: u32,
        stamp: Stamp,
        outcome: Result<FormatOutcome, FormatFailure>,
    ) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let revision = doc.revision().0;
        let Some(region) = self
            .analysis
            .embedded
            .hosts
            .get(&id)
            .and_then(|h| h.set.clone())
            .filter(|s| s.revision == revision && stamp.revision == revision)
            .and_then(|s| s.regions.get(index as usize).cloned())
        else {
            return;
        };
        let Some(provider) = self.region_analyser(&region.target.language) else {
            return;
        };
        let settings = settings_hash(&self.region_settings(id, &provider, &region));
        if self.analysis.stamp(&provider, revision, settings) != Some(stamp) {
            return;
        }
        let Some((_, codec)) = self.literals_binding(id) else {
            return;
        };
        let mut report = FormatReport {
            provider: provider.to_string(),
            kind: FormatReportKind::Unchanged,
            revision,
            edits: 0,
            skipped: Vec::new(),
            skipped_total: 0,
            reason: None,
        };
        let mut virtual_edits = Vec::new();
        let mut skipped = None;
        match outcome {
            Ok(FormatOutcome::Unchanged) => {}
            Ok(FormatOutcome::Complete { edits }) => {
                report.kind = FormatReportKind::Complete;
                virtual_edits = edits;
            }
            Ok(FormatOutcome::Partial { edits, skipped: s }) => {
                report.kind = FormatReportKind::Partial;
                virtual_edits = edits;
                skipped = Some(s);
            }
            Ok(FormatOutcome::Refused { reason, skipped: s }) => {
                report.kind = FormatReportKind::Refused;
                report.reason = Some(reason);
                skipped = Some(s);
            }
            Err(FormatFailure::Cancelled) => report.kind = FormatReportKind::Cancelled,
            Err(FormatFailure::TimedOut) => report.kind = FormatReportKind::TimedOut,
            Err(FormatFailure::Failed(why)) => {
                report.kind = FormatReportKind::Failed;
                report.reason = Some(why);
            }
        }
        let text = &self.documents[&id].text;
        if let Some(s) = &skipped {
            report.skipped_total = s.total;
            report.skipped = s
                .regions
                .iter()
                .filter_map(|r| {
                    let bytes = region.map.range_to_host_display(r.range.clone())?;
                    Some(SkippedSpan {
                        range: text.byte_to_char(bytes.start)..text.byte_to_char(bytes.end),
                        reason: r.reason.clone(),
                    })
                })
                .collect();
        }
        let mut host_edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        if !virtual_edits.is_empty() {
            let whole: String = text.rope().to_string();
            let literal = HostLiteral {
                text: &whole,
                revision,
                literal: &region.literal,
                codec: &*codec,
                placeholder: &default_placeholder,
            };
            let edits: Vec<(std::ops::Range<usize>, String)> = virtual_edits
                .into_iter()
                .map(|e| (e.range, e.text))
                .collect();
            match edits_to_host(&literal, &region, &edits) {
                Ok(mapped) => {
                    host_edits = mapped
                        .into_iter()
                        .map(|(r, t)| (text.byte_to_char(r.start)..text.byte_to_char(r.end), t))
                        .collect();
                }
                Err(why) => {
                    report.kind = FormatReportKind::Failed;
                    report.reason = Some(format!("the edits could not be written back: {why}"));
                    report.skipped.clear();
                    report.skipped_total = 0;
                }
            }
        }
        if !host_edits.is_empty() {
            for span in &mut report.skipped {
                let shift: isize = host_edits
                    .iter()
                    .filter(|(r, _)| r.end <= span.range.start)
                    .map(|(r, t)| t.chars().count() as isize - r.len() as isize)
                    .sum();
                span.range = span.range.start.saturating_add_signed(shift)
                    ..span.range.end.saturating_add_signed(shift);
            }
            report.edits = host_edits.len();
            match self.replace_ranges(id, host_edits, "Format Embedded Code") {
                Ok(()) => report.revision = self.documents[&id].revision().0,
                Err(why) => {
                    report.kind = FormatReportKind::Failed;
                    report.reason = Some(why);
                    report.edits = 0;
                    report.skipped.clear();
                    report.skipped_total = 0;
                }
            }
        }
        self.analysis_format_notify(id, &report);
        if let Some(host) = self.analysis.embedded.hosts.get_mut(&id) {
            host.format_report = Some(report);
        }
    }

    /// The last region formatting of `id` that was used.
    pub fn embedded_format_report(&self, id: DocumentId) -> Option<&FormatReport> {
        self.analysis
            .embedded
            .hosts
            .get(&id)?
            .format_report
            .as_ref()
    }

    /// How embedded regions stand for `id` (tests and status).
    pub fn embedded_status(&self, id: DocumentId) -> Option<EmbeddedStatus> {
        let host = self.analysis.embedded.hosts.get(&id)?;
        let revision = self.documents.get(&id)?.revision().0;
        Some(EmbeddedStatus {
            literals: host.literals.to_string(),
            regions: host.set.clone(),
            analysed: host
                .results
                .values()
                .filter(|r| r.stamp.revision == revision)
                .count(),
            unanalysed: host.unanalysed,
        })
    }
}
