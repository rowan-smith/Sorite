//! The engine-neutral plan model both readers produce.
//!
//! Only figures the plan records are kept. Derived values (self time, self
//! cost) are computed in [`super::render`] and labelled as derived there.

/// Which database wrote the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    PostgreSql,
    SqlServer,
}

impl Engine {
    pub fn label(self) -> &'static str {
        match self {
            Engine::PostgreSql => "PostgreSQL",
            Engine::SqlServer => "SQL Server",
        }
    }
}

/// One operator of a plan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlanNode {
    /// The operator (`Hash Join`, `Clustered Index Seek`).
    pub operation: String,
    /// The relation it reads, as the plan names it (`orders o`).
    pub target: Option<String>,
    /// The index it uses.
    pub index: Option<String>,
    /// Further recorded properties (join condition, sort key, filter), in
    /// the plan's own words.
    pub details: Vec<(String, String)>,
    /// Estimated rows per execution.
    pub estimated_rows: Option<f64>,
    /// Actual rows per execution (PostgreSQL reports rows per loop; SQL
    /// Server's total over all threads is divided by its executions).
    pub actual_rows: Option<f64>,
    /// Executions: PostgreSQL loops (every process's), SQL Server
    /// executions of the operator's branch (one per thread at most).
    pub executions: Option<f64>,
    /// Estimated cost of this operator and everything below it, in the
    /// engine's own unit.
    pub cost: Option<f64>,
    /// Measured time, when the plan is an actual plan.
    pub timing: Option<Timing>,
    /// Warnings the engine recorded on this operator.
    pub warnings: Vec<String>,
    /// This operator is the plan of a common table expression (a
    /// PostgreSQL `InitPlan` named `CTE x`). Its work is counted inside
    /// the scans that read the CTE, not by the operator it hangs under.
    pub defines_cte: Option<String>,
    /// This operator reads the named common table expression.
    pub scans_cte: Option<String>,
    pub children: Vec<PlanNode>,
}

impl PlanNode {
    /// `Seq Scan on orders o` / `Index Seek [dbo].[Orders] (IX_Date)`.
    pub fn title(&self) -> String {
        let mut title = self.operation.clone();
        if let Some(target) = &self.target {
            title.push_str(" on ");
            title.push_str(target);
        }
        if let Some(index) = &self.index {
            title.push_str(" using ");
            title.push_str(index);
        }
        title
    }
}

/// What an operator's elapsed figure covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeScope {
    /// The operator and everything below it (PostgreSQL; SQL Server row
    /// mode).
    Inclusive,
    /// The operator's own work only (SQL Server batch mode).
    Exclusive,
}

/// An operator's measured time, kept in the engine's terms.
///
/// Four different quantities are in play and are never mixed: the
/// statement's wall-clock time (a statement fact), an operator's elapsed
/// time ([`Timing::elapsed_ms`], inclusive or exclusive by
/// [`Timing::scope`]), its self time (derived in the renderer, only for
/// inclusive figures), and accumulated worker time
/// ([`Timing::worker_ms`]), which counts parallel work once per worker and
/// so can exceed the wall-clock time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    /// Elapsed milliseconds as one process or thread saw them.
    /// PostgreSQL: per-loop time × loops, divided by the processes below a
    /// Gather (their average, an approximation). SQL Server: the slowest
    /// thread.
    pub elapsed_ms: f64,
    pub scope: TimeScope,
    /// Time summed over every worker that ran the operator, when more than
    /// one did.
    pub worker_ms: Option<f64>,
    /// How many processes or threads ran it, when more than one did.
    pub workers: Option<u32>,
    /// CPU milliseconds summed over threads (SQL Server, when recorded).
    pub cpu_ms: Option<f64>,
}

/// One statement's plan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Statement {
    /// The statement text, when the plan records it.
    pub text: Option<String>,
    pub root: Option<PlanNode>,
    /// Statement-level figures (planning time, execution time, cost).
    pub facts: Vec<(String, String)>,
    /// Statement-level notes the engine recorded (missing index
    /// suggestions, statement warnings).
    pub notes: Vec<String>,
}

/// A whole plan document.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub engine: Engine,
    pub statements: Vec<Statement>,
    /// Actual figures are present (EXPLAIN ANALYZE, an actual plan).
    pub actual: bool,
    /// Operators read.
    pub nodes: usize,
}

/// Bounds of one read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadLimits {
    /// Most operators over the whole document.
    pub max_nodes: usize,
    /// Deepest operator nesting.
    pub max_depth: usize,
}

impl ReadLimits {
    pub const DEFAULT: ReadLimits = ReadLimits {
        max_nodes: 10_000,
        max_depth: 128,
    };
}
