//! Saved execution plans as artifacts (`sorite.sql/plan`).
//!
//! Reads PostgreSQL `EXPLAIN (FORMAT JSON)` output and SQL Server showplan
//! XML from the bytes the host read, never a path, and shows the operator
//! tree, the plan as text, the statements and findings from the plan's own
//! figures. Nothing is executed and no database is contacted. Every read
//! is bounded by operator count, nesting, the artifact budget's deadline
//! and cancellation, and the document limits.

use std::cell::RefCell;

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, Inspection, Probe, VirtualDocument,
};

pub mod model;
pub mod postgres;
pub mod render;
pub mod sqlserver;

pub use model::{Engine, Plan, PlanNode, ReadLimits, Statement, TimeScope, Timing};
pub use render::{FINDINGS_KEY, MISESTIMATE_RATIO, PLAN_KEY};

/// The artifact budget seen by the readers: a check that turns
/// cancellation or the deadline into a read error, remembering which.
#[derive(Debug)]
pub struct Budgeted<'a> {
    budget: Option<&'a Budget>,
    stopped: RefCell<Option<ArtifactError>>,
}

impl<'a> Budgeted<'a> {
    pub fn new(budget: Option<&'a Budget>) -> Self {
        Self {
            budget,
            stopped: RefCell::new(None),
        }
    }

    pub fn check(&self) -> Result<(), String> {
        if let Some(budget) = self.budget
            && let Err(error) = budget.check()
        {
            let text = error.to_string();
            *self.stopped.borrow_mut() = Some(error);
            return Err(text);
        }
        Ok(())
    }

    fn into_error(self, reason: String) -> ArtifactError {
        match self.stopped.into_inner() {
            Some(stopped) => stopped,
            None if reason.contains("more than") || reason.contains("deeper than") => {
                ArtifactError::Limit(reason)
            }
            None => ArtifactError::Malformed(reason),
        }
    }
}

/// Read a plan document of either engine (no budget: for tests and tools).
pub fn read_plan(name: &str, bytes: &[u8]) -> Result<Plan, String> {
    let budgeted = Budgeted::new(None);
    read_with(name, bytes, &budgeted)
}

fn read_with(name: &str, bytes: &[u8], budgeted: &Budgeted<'_>) -> Result<Plan, String> {
    let head = &bytes[..bytes.len().min(Probe::HEAD)];
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if sqlserver::sniff(extension.as_deref(), head)
        || head.starts_with(&[0xFF, 0xFE])
        || head.starts_with(&[0xFE, 0xFF])
    {
        sqlserver::read(bytes, ReadLimits::DEFAULT, budgeted)
    } else if postgres::sniff(head) || extension.as_deref() == Some("json") {
        postgres::read(bytes, ReadLimits::DEFAULT, budgeted)
    } else {
        Err("not a saved PostgreSQL (JSON) or SQL Server (showplan XML) plan".into())
    }
}

/// The plan inspector.
#[derive(Debug, Default)]
pub struct PlanProvider;

impl PlanProvider {
    pub fn new() -> Self {
        Self
    }

    fn build(
        &self,
        input: &ArtifactInput,
        budget: &Budget,
    ) -> Result<render::Built, ArtifactError> {
        let budgeted = Budgeted::new(Some(budget));
        let plan = match read_with(&input.name, &input.bytes, &budgeted) {
            Ok(plan) => plan,
            Err(reason) => return Err(budgeted.into_error(reason)),
        };
        budget.check()?;
        Ok(render::build(&plan, &input.name, &budget.limits))
    }
}

impl ArtifactProvider for PlanProvider {
    fn id(&self) -> &str {
        "plan"
    }

    fn label(&self) -> &str {
        "SQL execution plan"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        let extension = probe.extension();
        if sqlserver::sniff(extension.as_deref(), probe.head) {
            return true;
        }
        // UTF-16 showplans (as SSMS saves them) with another extension.
        if probe.head.starts_with(&[0xFF, 0xFE]) || probe.head.starts_with(&[0xFE, 0xFF]) {
            let little = probe.head[0] == 0xFF;
            let units: Vec<u16> = probe.head[2..]
                .chunks_exact(2)
                .map(|c| {
                    if little {
                        u16::from_le_bytes([c[0], c[1]])
                    } else {
                        u16::from_be_bytes([c[0], c[1]])
                    }
                })
                .collect();
            return String::from_utf16_lossy(&units).contains("<ShowPlanXML");
        }
        postgres::sniff(probe.head)
    }

    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        Ok(self.build(input, budget)?.inspection)
    }

    fn document(
        &self,
        input: &ArtifactInput,
        key: &str,
        budget: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        self.build(input, budget)?
            .documents
            .into_iter()
            .find(|d| d.key == key)
            .ok_or_else(|| ArtifactError::NotFound(key.to_owned()))
    }
}
