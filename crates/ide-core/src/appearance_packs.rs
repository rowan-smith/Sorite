//! The packs a person chose for the appearance (P4-035, ADR 0065): found
//! among the enabled extensions, read off the owner thread, and said
//! once when one cannot be used.

use std::path::PathBuf;
use std::sync::Arc;

use ide_extensions::{ActiveContributions, ExtensionSource};

use super::{Ide, Notice, PendingJob};
use crate::background::{Job, Outcome};
use crate::icon_images::IconImages;
use crate::icon_packs::{IconPackOffer, LoadOutcome};
use crate::invalidations::Invalidation;

impl Ide {
    /// The icon packs of the enabled extensions. Reads no file.
    pub(super) fn icon_pack_offers(
        &self,
        contributions: &ActiveContributions,
    ) -> Vec<IconPackOffer> {
        contributions
            .icon_packs
            .iter()
            .map(|contributed| {
                let record = self
                    .extensions
                    .records()
                    .iter()
                    .find(|r| r.id == contributed.extension_id && r.is_enabled());
                let folder = record.and_then(|r| match &r.source {
                    ExtensionSource::User(path) => Some(PathBuf::from(path)),
                    ExtensionSource::Bundled => None,
                });
                let version = record
                    .and_then(|r| r.manifest.as_ref())
                    .map_or_else(String::new, |m| m.version.clone());
                IconPackOffer::new(contributed, folder, version)
            })
            .collect()
    }

    /// Once per turn: read the chosen packs nothing reads yet, and pass on
    /// what the person should know. Nothing to do costs a look at the at
    /// most eight chosen packs.
    pub(super) fn icon_packs_tick(&mut self) {
        while let Some(job) = self.appearance.next_load() {
            let id = job.id.clone();
            match self.background.submit(Job::IconPack(job)) {
                Ok(ticket) => {
                    self.jobs.insert(ticket, PendingJob::IconPack(id));
                }
                Err(_) => {
                    // The queue is full: again next turn.
                    self.appearance.load_later(&id);
                    break;
                }
            }
        }
        self.icon_images.publish(self.appearance.loaded_packs());
        self.icon_images.tick();
        let slow = self.icon_images.take_notices();
        for text in self.appearance.take_notices().into_iter().chain(slow) {
            self.notices.push(Notice::Warning(text));
        }
    }

    /// What is wrong with an extension's icon packs that are in use: keys
    /// this version does not know, and files that could not be drawn.
    pub fn icon_pack_notes(&self, extension: &str) -> Vec<String> {
        let folder = self.extensions.records().iter().find_map(|r| {
            (r.id == extension).then_some(match &r.source {
                ExtensionSource::User(path) => Some(PathBuf::from(path)),
                ExtensionSource::Bundled => None,
            })?
        });
        let Some(folder) = folder else {
            return Vec::new();
        };
        let mut out: Vec<String> = self
            .appearance
            .loaded_packs()
            .iter()
            .filter(|p| p.folder == folder && !p.ignored.is_empty())
            .map(|p| {
                format!(
                    "Icon keys this version does not know: {}",
                    p.ignored.join(", ")
                )
            })
            .collect();
        out.extend(self.icon_images.problems_in(&folder));
        out
    }

    /// The images of contributed icons, for a frontend that paints.
    pub fn icon_images(&self) -> &Arc<IconImages> {
        &self.icon_images
    }

    pub(super) fn finish_icon_pack(&mut self, id: &str, outcome: Outcome) {
        let Outcome::IconPack(outcome) = outcome else {
            log::error!("mismatched icon pack result for {id}");
            self.appearance.load_later(id);
            return;
        };
        self.icon_pack_read(outcome);
    }

    fn icon_pack_read(&mut self, outcome: LoadOutcome) {
        if self.appearance.loaded(outcome, &self.languages) {
            self.mark(Invalidation::Appearance { slot: None });
        }
        self.icon_packs_tick();
    }
}
