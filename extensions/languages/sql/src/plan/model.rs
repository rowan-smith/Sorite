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
    /// Server's total is divided by its executions).
    pub actual_rows: Option<f64>,
    /// Executions (PostgreSQL loops, SQL Server actual executions).
    pub executions: Option<f64>,
    /// Estimated cost of this operator and everything below it, in the
    /// engine's own unit.
    pub cost: Option<f64>,
    /// Actual elapsed milliseconds of this operator and everything below it
    /// (PostgreSQL: per-loop time × loops).
    pub time_ms: Option<f64>,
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
