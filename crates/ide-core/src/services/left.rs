//! What runs of an earlier Sorite left in a service (P4H-014).
//!
//! What a run creates in a service outlives Sorite when Sorite is closed or
//! crashes before it could clean up. So a small record of each run is
//! written before anything is created, and deleted once what it created is
//! gone. The Sorite that runs it holds the record locked; the system gives
//! the lock back however that process ends.
//!
//! A later Sorite takes the records nobody holds, asks each service once
//! what still carries the mark of the run, and offers to remove exactly
//! that. It never removes anything by itself.
//!
//! ```text
//! Waiting (the connection may be used) -> Looking -> nothing there: forgotten
//!                                                 -> Offered -> Removing -> forgotten
//! ```

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use ide_contracts::{ContractError, ResourceNode, ServiceClass, ServiceConnectionId, service_line};
use serde::{Deserialize, Serialize};

use super::{Call, ConnectionState, OperationState, ServicesState};
use crate::Ide;
use crate::notifications as n;
use crate::subsystem::Cx;

/// Records looked at; more than runs can go on at once in two windows.
const MAX_RECORDS: usize = 64;
/// Largest record read, in bytes.
const MAX_RECORD: u64 = 16 * 1024;
/// Lines of the offer: a card shows this many. What does not fit is counted.
const MAX_LINES: usize = 4;
const VERSION: u32 = 1;
const EXTENSION: &str = "toml";
const KEY: &str = "service-runs-left";

/// The commands of the offer.
pub const REMOVE_LEFT: &str = "services.removeLeftovers";
pub const KEEP_LEFT: &str = "services.keepLeftovers";

/// What is kept of a run. Nothing in it is trusted to say what may be
/// done: that is asked of the connection and the service's kind again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Record {
    pub version: u32,
    /// The configuration, for the person.
    pub name: String,
    pub connection: u64,
    pub service: String,
    /// Where the connection led.
    pub place: String,
    /// What was started, as the kind calls it.
    pub run: String,
}

impl Record {
    pub fn new(
        name: &str,
        connection: ServiceConnectionId,
        service: &str,
        place: &str,
        run: &str,
    ) -> Self {
        Self {
            version: VERSION,
            name: service_line(name),
            connection: connection.0,
            service: service.to_owned(),
            place: place.to_owned(),
            run: run.to_owned(),
        }
    }
}

/// A record on disk, held by this process.
#[derive(Debug)]
pub(super) struct Held {
    path: PathBuf,
    /// Keeps the lock.
    file: File,
}

/// Whether `mark` is one [`super::runs`] could have made. The name of a
/// file is not used for anything else.
fn is_mark(mark: &str) -> bool {
    mark.strip_prefix("sorite-")
        .is_some_and(|m| m.len() == 32 && m.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

impl Held {
    pub fn write(folder: &Path, mark: &str, record: &Record) -> std::io::Result<Self> {
        crate::recovery::create_private_dir(folder)?;
        let path = folder.join(format!("{mark}.{EXTENSION}"));
        let text = toml::to_string(record).map_err(std::io::Error::other)?;
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;
        let mut held = Self { path, file };
        let written = held
            .file
            .try_lock()
            .map_err(std::io::Error::from)
            .and_then(|()| held.file.write_all(text.as_bytes()))
            // Nothing is created in the service before this is on disk.
            .and_then(|()| held.file.sync_data());
        if let Err(why) = written {
            held.forget();
            return Err(why);
        }
        Ok(held)
    }

    /// What it was about is gone, or stays on purpose.
    pub fn forget(self) {
        let _ = std::fs::remove_file(&self.path);
    }

    /// The record at `path`, when no Sorite holds it.
    fn take(path: PathBuf) -> Option<(Self, Option<Record>)> {
        let file = OpenOptions::new().read(true).write(true).open(&path).ok()?;
        file.try_lock().ok()?;
        let mut held = Self { path, file };
        let mut text = String::new();
        let read = (&mut held.file)
            .take(MAX_RECORD + 1)
            .read_to_string(&mut text);
        let record = read
            .is_ok_and(|n| n as u64 <= MAX_RECORD)
            .then(|| toml::from_str::<Record>(&text).ok())
            .flatten();
        Some((held, record))
    }
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    /// Until the connection may be used; asked once more when it is
    /// connected, if it could not answer before.
    Waiting {
        failed: bool,
    },
    Looking,
    /// What is still there, by name.
    Offered(Vec<String>),
    Removing(u64, Vec<String>),
}

#[derive(Debug)]
pub(super) struct Left {
    mark: String,
    record: Record,
    held: Held,
    state: State,
}

/// The records of runs, and what earlier ones left.
#[derive(Debug, Default)]
pub(super) struct Leftovers {
    pub folder: PathBuf,
    /// By a number of this session, as the calls about them have.
    all: Vec<(u64, Left)>,
    /// What the person was told changed.
    tell: bool,
    /// The offer they see.
    offer: Option<n::NotificationId>,
}

impl Leftovers {
    /// Take the records no Sorite holds. Without any this is one look for
    /// a folder that is not there.
    pub fn load(&mut self, folder: PathBuf, mut id: impl FnMut() -> u64) {
        for entry in std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .take(MAX_RECORDS)
        {
            let path = entry.path();
            let mark = path.file_stem().and_then(|m| m.to_str()).map(str::to_owned);
            let Some(mark) = mark.filter(|m| is_mark(m)) else {
                continue;
            };
            if path.extension().is_none_or(|e| e != EXTENSION)
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            match Held::take(path) {
                Some((held, Some(record))) if record.version == VERSION => {
                    self.found(id(), mark, record, held);
                }
                // Cut off before it was complete, so before anything was
                // created.
                Some((held, None)) => held.forget(),
                // A newer Sorite's, or in use.
                _ => {}
            }
        }
        self.folder = folder;
    }

    /// A record of a run that no Sorite cleans up after.
    pub fn found(&mut self, id: u64, mark: String, record: Record, held: Held) {
        let left = Left {
            mark,
            record,
            held,
            state: State::Waiting { failed: false },
        };
        self.all.push((id, left));
    }

    fn get(&mut self, id: u64) -> Option<&mut Left> {
        self.all.iter_mut().find(|(i, _)| *i == id).map(|(_, l)| l)
    }

    fn forget(&mut self, id: u64) {
        if let Some(at) = self.all.iter().position(|(i, _)| *i == id) {
            self.all.remove(at).1.held.forget();
            self.tell = true;
        }
    }
}

impl ServicesState {
    /// The connection a record is about, while it leads to the same place
    /// and may be used.
    fn left_reach(&self, record: &Record) -> Option<ServiceConnectionId> {
        let id = ServiceConnectionId(record.connection);
        let c = self.connections.get(&id)?;
        (c.kind == record.service
            && c.allowed_place() == record.place
            && !c.held
            && self.not_ready(id).is_none()
            && self.access_moved(id).is_none()
            && c.may(&[ServiceClass::Inspect]).is_ok()
            && !self.secrets_wait(id))
        .then_some(id)
    }

    fn left_look(&mut self, cx: &mut Cx<'_>) {
        for at in 0..self.left.all.len() {
            let (id, left) = &self.left.all[at];
            let State::Waiting { failed } = left.state else {
                continue;
            };
            let Some(connection) = self.left_reach(&left.record) else {
                continue;
            };
            let connected = matches!(
                self.connections[&connection].state,
                ConnectionState::Connected(_)
            );
            if failed && !connected {
                continue;
            }
            let call = Call::Look {
                run: *id,
                mark: Some(left.mark.clone()),
                ids: Vec::new(),
            };
            let asked = self.call(cx, connection, call);
            self.left.all[at].1.state = match asked {
                Ok(_) => State::Looking,
                Err(_) => State::Waiting { failed: true },
            };
        }
    }

    /// What a service said of what a run left. `false`: it is not about
    /// one.
    pub(super) fn left_looked(
        &mut self,
        run: u64,
        nodes: &Result<Vec<ResourceNode>, ContractError>,
    ) -> bool {
        let Some(left) = self.left.get(run) else {
            return false;
        };
        if left.state != State::Looking {
            return true;
        }
        match nodes {
            Ok(nodes) if nodes.is_empty() => self.left.forget(run),
            Ok(nodes) => {
                left.state = State::Offered(nodes.iter().map(|n| n.label.clone()).collect());
                self.left.tell = true;
            }
            Err(_) => left.state = State::Waiting { failed: true },
        }
        true
    }

    /// Remove what one run left, listed like every other operation.
    fn left_remove(&mut self, cx: &mut Cx<'_>, run: u64) -> Result<u64, ContractError> {
        let left = self.left.get(run).ok_or(ContractError::Stale)?;
        let (record, mark) = (left.record.clone(), left.mark.clone());
        self.follow_file(cx);
        let id = self.left_reach(&record).ok_or(ContractError::Stale)?;
        let classes = self
            .descriptor(&record.service)
            .and_then(|kind| kind.run_type(&record.run))
            .map(|run| run.classes.clone())
            .ok_or(ContractError::Unsupported)?;
        let title = format!("Clean up after {}", record.name);
        self.run_operation(cx, id, title, &classes, |operation, _| Call::CleanUp {
            operation,
            mark,
            classes: classes.clone(),
        })
    }

    /// See how removing is doing. What could not be removed is still
    /// offered, with why.
    fn left_follow(&mut self) -> Vec<String> {
        let mut why = Vec::new();
        let removing: Vec<(u64, u64)> = self
            .left
            .all
            .iter()
            .filter_map(|(id, l)| match l.state {
                State::Removing(op, _) => Some((*id, op)),
                _ => None,
            })
            .collect();
        for (id, op) in removing {
            match self.operation_now(op).map(|(s, _)| s) {
                Some(s) if s.is_live() => {}
                None | Some(OperationState::Completed(_)) => self.left.forget(id),
                Some(s) => {
                    self.left.tell = true;
                    if let Some(left) = self.left.get(id)
                        && let State::Removing(_, names) = &mut left.state
                    {
                        let names = std::mem::take(names);
                        why.push(format!("{}: {}", left.record.name, s.text()));
                        left.state = State::Offered(names);
                    }
                }
            }
        }
        why
    }
}

/// The lines of the offer: why something was not removed, what is there, and
/// how much more.
fn lines(offered: &[String], why: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    if !why.is_empty() {
        lines.push(format!("Not removed: {}", why.join("; ")));
    }
    let room = MAX_LINES - lines.len();
    let shown = if offered.len() > room {
        room - 1
    } else {
        offered.len()
    };
    lines.extend(offered[..shown].iter().cloned());
    if let more @ 1.. = offered.len() - shown {
        lines.push(format!("and {more} more"));
    }
    lines
}

impl Ide {
    /// Look for what earlier runs left, and offer to remove it.
    pub(super) fn services_left_tick(&mut self) {
        if self.service_connections.left.all.is_empty() && !self.service_connections.left.tell {
            return;
        }
        let why = self.service_connections.left_follow();
        self.with_services(ServicesState::left_look);
        if std::mem::take(&mut self.service_connections.left.tell) {
            self.services_left_tell(&why);
        }
    }

    fn services_left_tell(&mut self, why: &[String]) {
        // Each on a line of its own, so that the person sees what goes.
        let offered: Vec<String> = self
            .services_left()
            .into_iter()
            .flat_map(|(run, names)| {
                names
                    .into_iter()
                    .map(move |name| format!("{} ({run})", service_line(&name)))
            })
            .collect();
        let key = n::NotificationSource::Subsystem("services");
        if offered.is_empty() {
            if let Some(offer) = self.service_connections.left.offer.take() {
                self.dismiss_notification(offer);
            }
            return;
        }
        let mut spec = n::NotificationSpec::new(
            n::NotificationLevel::Warning,
            key,
            "Left in a service by earlier runs",
            lines(&offered, why).join("\n"),
        );
        spec.key = Some(KEY.into());
        spec.actions = [("Remove", REMOVE_LEFT), ("Keep", KEEP_LEFT)]
            .map(|(title, command)| n::NotificationAction {
                title: title.into(),
                command: command.into(),
            })
            .into();
        spec.target = Some(n::NotificationTarget::View(super::SERVICES_VIEW.into()));
        self.service_connections.left.offer = Some(self.notify(spec));
    }

    /// What earlier runs left and the person can remove: each run's name,
    /// and what is still there.
    pub fn services_left(&self) -> Vec<(String, Vec<String>)> {
        self.service_connections
            .left
            .all
            .iter()
            .filter_map(|(_, l)| match &l.state {
                State::Offered(names) => Some((l.record.name.clone(), names.clone())),
                _ => None,
            })
            .collect()
    }

    /// Remove what earlier runs left, as it was offered.
    pub fn services_remove_left(&mut self) {
        let offered = self.services_left_ids();
        let mut why = Vec::new();
        for id in offered {
            let started = self.with_services(|state, cx| state.left_remove(cx, id));
            let Some(left) = self.service_connections.left.get(id) else {
                continue;
            };
            match started {
                Ok(op) => {
                    if let State::Offered(names) = &mut left.state {
                        left.state = State::Removing(op, std::mem::take(names));
                    }
                }
                Err(err) => why.push(format!(
                    "{}: {}",
                    left.record.name,
                    service_line(&err.to_string())
                )),
            }
        }
        if !why.is_empty() {
            self.services_left_tell(&why);
        }
    }

    /// Leave it where it is, and do not ask again.
    pub fn services_keep_left(&mut self) {
        for id in self.services_left_ids() {
            self.service_connections.left.forget(id);
        }
        self.services_left_tell(&[]);
    }

    fn services_left_ids(&self) -> Vec<u64> {
        let all = &self.service_connections.left.all;
        all.iter()
            .filter(|(_, l)| matches!(l.state, State::Offered(_)))
            .map(|(id, _)| *id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offer_names_what_fits_and_counts_the_rest() {
        let all: Vec<String> = (1..=6).map(|n| format!("c{n}")).collect();
        assert_eq!(lines(&all[..4], &[]), ["c1", "c2", "c3", "c4"]);
        assert_eq!(lines(&all, &[]), ["c1", "c2", "c3", "and 3 more"]);
        let why = ["busy".to_owned()];
        assert_eq!(
            lines(&all, &why),
            ["Not removed: busy", "c1", "c2", "and 4 more"]
        );
    }
}
