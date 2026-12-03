//! Rule Executor - Execute Vue Flow rules with RuleFlow
//!
//! Executes rule flow by:
//! 1. Traversing nodes from start to end
//! 2. For each node: reading node-local variables, evaluating conditions
//! 3. Executing actions and following wires

use crate::error::Result;
use crate::logger::format_conditions;
use crate::types::{
    CalculationRule, FlowCondition, Rule, RuleNode, RuleSwitchBranch, RuleValueAssignment,
    RuleVariable, RuleWires,
};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, RwLock};
use voltage_calc::{CalcEngine, MemoryStateStore, StateStore};
use voltage_model::{PointType, ValidationConfig, validate_value};
use voltage_routing::{
    RoutingCache, route_context_from_target, set_action_point_with_target,
    set_action_point_with_target_at, validate_action_value,
};
use voltage_rtdb::numfmt::precomputed;
use voltage_rtdb::traits::Rtdb;
use voltage_rtdb::{KeySpaceConfig, SystemTimeProvider, TimeProvider};
use voltage_rtdb_shm::{ActionDispatch, DispatchOutcome, UnifiedReader};

/// Convert dynamic point type string to static str for zero-allocation ActionResult
#[inline]
fn point_type_to_static(pt: Option<&str>, default: &'static str) -> &'static str {
    match pt {
        Some("M") | Some("measurement") => "M",
        Some("A") | Some("action") => "A",
        Some("T") | Some("telemetry") => "T",
        Some("S") | Some("status") => "S",
        Some("C") | Some("control") => "C",
        _ => default,
    }
}

/// Validate variable fields and sanitize value for write operations.
///
/// Common validation shared by `execute_rule_change`, `write_calculation_result`,
/// and `write_period_delta_result`. Returns `(instance_id, point_id, sanitized_value, point_type)`
/// or a failed `ActionResult` if validation fails.
fn validate_write_target(
    variable: &RuleVariable,
    raw_value: f64,
    default_point_type: &'static str,
    context: &str,
) -> std::result::Result<(u32, u32, f64, &'static str), ActionResult> {
    let config = ValidationConfig::default();
    let pt = point_type_to_static(variable.point_type.as_deref(), default_point_type);

    // Reject NaN/Inf/out-of-range — never silently coerce to 0.0. The old
    // sanitize_value path turned a malformed compute result into a real
    // SCADA write of 0, which is the exact failure mode this skill is
    // sealing across the codebase. Caller treats Err as "skip this action".
    let value = match validate_value(raw_value, &config) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                "{} skipped: value {} failed validation ({}) (variable '{}')",
                context,
                raw_value,
                e,
                variable.name
            );
            return Err(ActionResult {
                target_type: "instance",
                target_id: variable.instance.unwrap_or(0),
                point_type: pt,
                point_id: variable.point.unwrap_or(0),
                value: f64::NAN,
                success: false,
            });
        },
    };

    let instance_id = variable.instance.ok_or_else(|| {
        tracing::error!(
            "{} skipped: variable '{}' missing instance_id",
            context,
            variable.name
        );
        ActionResult {
            target_type: "instance",
            target_id: 0,
            point_type: pt,
            point_id: 0,
            value,
            success: false,
        }
    })?;

    let point = variable.point.ok_or_else(|| {
        tracing::error!(
            "{} skipped: variable '{}' missing point_id (instance_id={})",
            context,
            variable.name,
            instance_id
        );
        ActionResult {
            target_type: "instance",
            target_id: instance_id,
            point_type: pt,
            point_id: 0,
            value,
            success: false,
        }
    })?;

    Ok((instance_id, point, value, pt))
}

/// Create or reuse a cached snapshot of variable values.
///
/// Returns the cached `Arc` if `values_changed` is false, otherwise creates a new one.
fn snapshot_or_reuse(
    cache: &mut Option<Arc<HashMap<String, f64>>>,
    values: &HashMap<String, f64>,
    values_changed: bool,
) -> Arc<HashMap<String, f64>> {
    if !values_changed && let Some(snapshot) = cache.as_ref() {
        return Arc::clone(snapshot);
    }
    let snapshot = Arc::new(values.clone());
    *cache = Some(Arc::clone(&snapshot));
    snapshot
}

/// Evaluate a formula in Reverse Polish Notation (RPN)
/// Convert a JSON token array `["X1", "+", "X2"]` to an expression string `"X1 + X2"`,
/// then evaluate via the shared `formula::evaluate_formula` engine (evalexpr).
fn evaluate_token_formula(
    tokens: &[serde_json::Value],
    values: &HashMap<String, f64>,
) -> Option<f64> {
    // Build expression string from tokens
    let expr: String = tokens
        .iter()
        .map(|t| match t {
            serde_json::Value::String(s) => Cow::Borrowed(s.as_str()),
            serde_json::Value::Number(n) => Cow::Owned(n.to_string()),
            other => Cow::Owned(other.to_string()),
        })
        .collect::<Vec<_>>()
        .join(" ");

    match crate::formula::evaluate_formula(&expr, values) {
        Ok(val) => Some(val),
        Err(e) => {
            tracing::warn!("Formula '{}' evaluation failed: {}", expr, e);
            None
        },
    }
}

/// Build an ActionResult marking that a rule action was skipped because the
/// resolved value couldn't be determined (missing variable, unsupported type).
/// Carries the variable's identity so caller and logs can attribute the skip.
fn action_skipped(variable: &RuleVariable, reason: &str) -> ActionResult {
    tracing::warn!(
        "Rule action skipped (variable '{}', instance={:?}, point={:?}): {}",
        variable.name,
        variable.instance,
        variable.point,
        reason
    );
    ActionResult {
        target_type: "instance",
        target_id: variable.instance.unwrap_or(0),
        point_type: point_type_to_static(variable.point_type.as_deref(), "A"),
        point_id: variable.point.unwrap_or(0),
        value: f64::NAN,
        success: false,
    }
}

/// Outcome of one variable-read pass for a node.
///
/// Captures both "did anything change?" (for snapshot-cache reuse) and
/// "which variables were unavailable?" (so callers can skip evaluation
/// instead of substituting 0.0 for absent readings — silently triggering
/// conditions like "current < threshold" on missing data).
#[derive(Debug, Default)]
pub(crate) struct RuleReadOutcome {
    pub values_changed: bool,
    /// Variables whose data was unavailable this cycle (no SHM hit, no Redis
    /// field, or RPC failure). Caller MUST short-circuit rule evaluation when
    /// non-empty.
    pub missing: Vec<String>,
    /// Per-point values read this pass, keyed by stable cache_key format
    /// ("M:{instance}:{point}" / "A:{instance}:{point}"). Scheduler uses
    /// this to advance OnChange last_value against the values executor
    /// actually saw — not the Redis snapshot from phase 0 which may lag SHM.
    pub point_values: HashMap<String, f64>,
}

/// Result of executing a rule
#[derive(Debug, Clone, Serialize)]
pub struct RuleExecutionResult {
    pub rule_id: i64,
    pub success: bool,
    pub actions_executed: Vec<ActionResult>,
    pub error: Option<String>,
    pub execution_path: Vec<String>, // Node IDs visited
    /// Machine-readable trace of nodes visited and output edges activated.
    /// `execution_path` is retained during the API migration.
    pub execution_graph: ExecutionGraph,
    /// Matched condition expression (e.g., "X1>=49" or "X1>10 && X2<50")
    pub matched_condition: Option<String>,
    /// Variable values at execution time (for logging)
    /// Arc-shared to avoid cloning the full HashMap on each node
    pub variable_values: Arc<HashMap<String, f64>>,
    /// Per-point values actually read during execution, keyed by stable
    /// point identifier ("M:{instance}:{point}" / "A:{instance}:{point}").
    /// Scheduler uses this to advance OnChange `last_value` against the
    /// values the executor really saw (SHM-first), not the Redis snapshot
    /// taken in phase 0 which may lag SHM and produce wrong deadband state.
    pub point_values: Arc<HashMap<String, f64>>,
    /// Node execution details for debugging/visualization
    pub node_details: HashMap<String, NodeExecutionDetail>,
}

/// Machine-readable trace of one rule execution.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ExecutionGraph {
    pub nodes: Vec<ExecutionGraphNode>,
    pub edges: Vec<ExecutionGraphEdge>,
}

/// Processing outcome for a node that the executor visited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionNodeStatus {
    Executed,
    Skipped,
    Failed,
}

/// One node visited during this execution.
#[derive(Debug, Clone, Serialize)]
pub struct ExecutionGraphNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: &'static str,
    pub label: &'static str,
    pub status: ExecutionNodeStatus,
    pub terminal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_reason: Option<String>,
}

/// One output edge selected by a node during this execution.
///
/// An activated edge means the source selected and scheduled the target. The
/// target may already have run when a cycle or diamond reconverges, because
/// the executor intentionally visits each node at most once.
#[derive(Debug, Clone, Serialize)]
pub struct ExecutionGraphEdge {
    pub source: String,
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl ExecutionGraph {
    fn push_node(&mut self, id: &str, node_type: &'static str, label: &'static str) {
        self.nodes.push(ExecutionGraphNode {
            id: id.to_string(),
            node_type,
            label,
            status: ExecutionNodeStatus::Executed,
            terminal: false,
            terminal_kind: None,
            terminal_reason: None,
        });
    }

    fn finish_node(
        &mut self,
        id: &str,
        status: ExecutionNodeStatus,
        terminal_kind: Option<&'static str>,
        reason: Option<String>,
    ) {
        if let Some(node) = self.nodes.iter_mut().rev().find(|node| node.id == id) {
            node.status = status;
            node.terminal = terminal_kind.is_some();
            node.terminal_kind = terminal_kind;
            node.terminal_reason = reason;
        }
    }

    fn activate_edges<I>(&mut self, source: &str, port: Option<&str>, targets: I) -> Vec<String>
    where
        I: IntoIterator<Item = String>,
    {
        let targets: Vec<String> = targets.into_iter().collect();
        self.edges
            .extend(targets.iter().map(|target| ExecutionGraphEdge {
                source: source.to_string(),
                target: target.clone(),
                port: port.map(str::to_string),
                label: port.map(str::to_string),
            }));
        targets
    }
}

/// Record of an executed action
///
/// All fields are Copy types, making this struct zero-cost to clone.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ActionResult {
    /// Target type: "instance" or "channel"
    pub target_type: &'static str,
    /// Target ID (instance_id or channel_id)
    pub target_id: u32,
    /// Point type (M/A for instance, T/S/C/A for channel)
    pub point_type: &'static str,
    /// Point ID
    pub point_id: u32,
    /// Value written (f64 for zero-allocation)
    pub value: f64,
    /// Whether the action succeeded
    pub success: bool,
}

/// Execution details for a single node (for debugging/visualization)
#[derive(Debug, Clone, Serialize)]
pub struct NodeExecutionDetail {
    /// Node type: "start", "switch", "change", "end", "calculation"
    pub node_type: &'static str,
    /// Variable values when entering this node (Arc-shared snapshot)
    pub input_values: Arc<HashMap<String, f64>>,
    /// Condition evaluation results (for Switch nodes)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition_results: Option<Vec<ConditionResult>>,
    /// The matched output port (for Switch nodes)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_port: Option<String>,
    /// Actions executed (for ChangeValue nodes)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<ActionResult>>,
    /// True when this node ended its branch without handing off to any
    /// downstream node — either a Switch whose conditions matched no
    /// branch, or an action node with no configured output wire. This is
    /// normal, expected flow control (a branch of the graph simply has
    /// nothing more to do), NOT an execution error: it does not set
    /// `RuleExecutionResult.error` or flip `success` to false.
    pub terminal: bool,
}

/// Result of evaluating a single condition branch
#[derive(Debug, Clone, Serialize)]
pub struct ConditionResult {
    /// The condition expression (e.g., "X1>=49")
    pub expression: String,
    /// Whether this condition evaluated to true
    pub result: bool,
    /// The output port name for this condition
    pub port: String,
}

/// Rule executor
///
/// Uses SharedMemory (~5μs, cross-process mmap) with Redis (~1ms) as remote fallback.
pub struct RuleExecutor<R: Rtdb, S: StateStore = MemoryStateStore> {
    rtdb: Arc<R>,
    routing_cache: Arc<RoutingCache>,
    /// State store for stateful calculation functions (integrate, moving_avg, etc.)
    state_store: Arc<S>,
    /// Optional UnifiedReader for cross-process zero-copy reads
    shared_reader: RwLock<Option<Arc<UnifiedReader>>>,
    /// Optional shared ActionDispatch for M2C SHM+UDS writes. Reusing the
    /// same dispatch instance as modsrv guarantees the writer_generation
    /// check trips uniformly — without this, rule-engine actions after a
    /// comsrv restart silently target wrong slots.
    action_dispatch: Option<Arc<dyn ActionDispatch>>,
}

impl<R: Rtdb> RuleExecutor<R, MemoryStateStore> {
    /// Create with default MemoryStateStore
    pub fn new(rtdb: Arc<R>, routing_cache: Arc<RoutingCache>) -> Self {
        Self {
            rtdb,
            routing_cache,
            state_store: Arc::new(MemoryStateStore::new()),
            shared_reader: RwLock::new(None),
            action_dispatch: None,
        }
    }
}

impl<R: Rtdb, S: StateStore> RuleExecutor<R, S> {
    /// Create with custom state store
    pub fn with_state_store(
        rtdb: Arc<R>,
        routing_cache: Arc<RoutingCache>,
        state_store: Arc<S>,
    ) -> Self {
        Self {
            rtdb,
            routing_cache,
            state_store,
            shared_reader: RwLock::new(None),
            action_dispatch: None,
        }
    }

    /// Enable UnifiedReader for cross-process zero-copy reads
    ///
    /// When enabled, `read_rule_variables()` uses two-tier priority:
    /// 1. SharedMemory (~5μs) - cross-process mmap, highest priority
    /// 2. Redis (~1ms) - remote fallback
    ///
    /// SharedMemory is populated by comsrv and works on any filesystem.
    pub fn with_shared_reader(mut self, reader: Arc<UnifiedReader>) -> Self {
        self.shared_reader = RwLock::new(Some(reader));
        self
    }

    pub(crate) fn shared_reader(&self) -> Option<Arc<UnifiedReader>> {
        self.shared_reader
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(crate) fn replace_shared_reader(&self, reader: Arc<UnifiedReader>) {
        *self
            .shared_reader
            .write()
            .unwrap_or_else(|error| error.into_inner()) = Some(reader);
    }

    /// Enable shared ActionDispatch for M2C SHM+UDS writes.
    ///
    /// The caller must pass the same `Arc<ShmDispatch>` that modsrv uses
    /// for its HTTP control path so generation checks and rebuild signals
    /// stay coherent across both code paths.
    pub fn with_action_dispatch(mut self, dispatch: Arc<dyn ActionDispatch>) -> Self {
        self.action_dispatch = Some(dispatch);
        self
    }

    /// Execute a rule with RuleFlow.
    ///
    /// Traverses the flow graph via a work queue rather than a single
    /// `current_id` — a node's output wires may fan out to more than one
    /// downstream node (the flow editor allows connecting one port to
    /// several cards), and every one of them actually runs, not just the
    /// first. Each node is visited at most once per execution (the
    /// `visited` guard), which also makes cycles harmless without needing a
    /// separate iteration cap.
    ///
    /// `success`/`error` reflect *engine* health, not "did every branch
    /// reach an End node": a Switch whose conditions matched no branch, or
    /// an action node with no configured output wire, just ends that
    /// branch (see `NodeExecutionDetail.terminal`) — it is normal flow
    /// control, not a failure. Only real problems (node not found, missing
    /// variable data, formula errors, a Start node with no output wire)
    /// are collected into `error`; branches fail independently of each
    /// other, so one bad branch does not hide actions taken by another.
    pub async fn execute(&self, rule: &Rule) -> Result<RuleExecutionResult> {
        let mut result = RuleExecutionResult {
            rule_id: rule.id,
            success: false,
            actions_executed: vec![],
            error: None,
            execution_path: vec![],
            execution_graph: ExecutionGraph::default(),
            matched_condition: None,
            variable_values: Arc::new(HashMap::new()),
            point_values: Arc::new(HashMap::new()),
            node_details: HashMap::new(),
        };

        // Shared across the whole run: every node reads/writes into the
        // same flat maps (this predates branching and is unchanged by it —
        // two branches referencing the same variable name still see/clobber
        // each other, same as a linear flow always did).
        let mut values: HashMap<String, f64> = HashMap::new();
        // Mirror of `values` keyed by point identifier (M:{inst}:{point} or
        // A:{inst}:{point}) so scheduler can advance OnChange last_value
        // against what the executor actually saw, not the Redis snapshot.
        let mut point_values: HashMap<String, f64> = HashMap::new();
        let mut values_snapshot: Option<Arc<HashMap<String, f64>>> = None;
        // Real engine errors, collected across all branches instead of
        // aborting the whole run on the first one.
        let mut branch_errors: Vec<String> = Vec::new();

        let mut queue: VecDeque<String> = VecDeque::new();
        queue.push_back(rule.flow.start_node.clone());
        let mut visited: HashSet<String> = HashSet::new();
        // Belt-and-suspenders cap on total distinct nodes visited. The
        // `visited` guard alone already bounds this to `flow.nodes.len()`
        // (a node can't be (re-)queued productively once visited), so this
        // only trips on pathologically large flows.
        const MAX_VISITS: usize = 1000;

        while let Some(current_id) = queue.pop_front() {
            if !visited.insert(current_id.clone()) {
                continue; // already ran this node (cycle or diamond reconvergence)
            }
            if visited.len() > MAX_VISITS {
                branch_errors.push("Execution exceeded maximum node visits".to_string());
                break;
            }

            result.execution_path.push(current_id.clone());

            let node = match rule.flow.nodes.get(current_id.as_str()) {
                Some(n) => n,
                None => {
                    let reason = format!("Node not found: {}", current_id);
                    result
                        .execution_graph
                        .push_node(&current_id, "unknown", "Unknown");
                    result.execution_graph.finish_node(
                        &current_id,
                        ExecutionNodeStatus::Failed,
                        Some("node_not_found"),
                        Some(reason.clone()),
                    );
                    branch_errors.push(reason);
                    continue;
                },
            };
            let (node_type, node_label) = match node {
                RuleNode::Start { .. } => ("start", "START"),
                RuleNode::End => ("end", "END"),
                RuleNode::Switch { .. } => ("switch", "Switch Function"),
                RuleNode::ChangeValue { .. } => ("change", "Change Value"),
                RuleNode::Calculation { .. } => ("calculation", "Calculation"),
                RuleNode::PeriodDelta { .. } => ("periodDelta", "Period Delta"),
            };
            result
                .execution_graph
                .push_node(&current_id, node_type, node_label);

            match node {
                RuleNode::End => {
                    result.execution_graph.finish_node(
                        &current_id,
                        ExecutionNodeStatus::Executed,
                        Some("end"),
                        Some("End node reached".to_string()),
                    );
                },
                RuleNode::Start { wires } => {
                    if wires.default.is_empty() {
                        let reason = "Start node has no output wire".to_string();
                        result.execution_graph.finish_node(
                            &current_id,
                            ExecutionNodeStatus::Failed,
                            Some("no_downstream"),
                            Some(reason.clone()),
                        );
                        branch_errors.push(reason);
                    } else {
                        let targets = result.execution_graph.activate_edges(
                            &current_id,
                            None,
                            wires.default.iter().cloned(),
                        );
                        queue.extend(targets);
                    }
                },
                RuleNode::Switch {
                    variables,
                    rule: rules,
                    wires,
                } => {
                    // Read node-local variables. Missing variables → skip this
                    // cycle so absent data can never trigger threshold rules
                    // (a 0.0 fallback would fire "X1 < 5" on missing readings).
                    let outcome = match self.read_rule_variables(variables, &mut values).await {
                        Ok(o) => o,
                        Err(e) => {
                            let reason = format!("Failed to read variables: {}", e);
                            result.execution_graph.finish_node(
                                &current_id,
                                ExecutionNodeStatus::Failed,
                                Some("execution_error"),
                                Some(reason.clone()),
                            );
                            branch_errors.push(reason);
                            continue;
                        },
                    };
                    point_values.extend(outcome.point_values);
                    if !outcome.missing.is_empty() {
                        let reason = format!(
                            "Rule cycle skipped: variables unavailable: {}",
                            outcome.missing.join(", ")
                        );
                        result.execution_graph.finish_node(
                            &current_id,
                            ExecutionNodeStatus::Skipped,
                            Some("variables_unavailable"),
                            Some(reason.clone()),
                        );
                        branch_errors.push(reason);
                        continue;
                    }
                    let values_changed = outcome.values_changed;

                    // Snapshot values when entering this node (reuse cache if nothing changed)
                    let snapshot = snapshot_or_reuse(&mut values_snapshot, &values, values_changed);

                    // Evaluate all conditions for debugging/visualization
                    let condition_results = self.evaluate_all_conditions(rules, &values);

                    // Evaluate switch rules: every wire target of the first
                    // matching branch runs (fan-out), not just the first.
                    let (targets, matched_port, matched_cond) =
                        self.evaluate_rule_switch_with_details(rules, wires, &values);
                    if matched_cond.is_some() {
                        result.matched_condition = matched_cond;
                    }

                    let terminal = targets.is_empty();
                    result.node_details.insert(
                        current_id.clone(),
                        NodeExecutionDetail {
                            node_type: "switch",
                            input_values: snapshot,
                            condition_results: Some(condition_results),
                            matched_port: matched_port.clone(),
                            actions: None,
                            terminal,
                        },
                    );
                    if terminal {
                        result.execution_graph.finish_node(
                            &current_id,
                            ExecutionNodeStatus::Executed,
                            Some("no_matching_branch"),
                            Some("No branch condition matched".to_string()),
                        );
                    } else {
                        let targets = result.execution_graph.activate_edges(
                            &current_id,
                            matched_port.as_deref(),
                            targets.into_iter().map(String::from),
                        );
                        queue.extend(targets);
                    }
                },
                RuleNode::ChangeValue {
                    variables,
                    rule: assignments,
                    wires,
                } => {
                    // Read target variables. Skip the cycle on missing data —
                    // a 0.0 fallback would write meaningless action values.
                    let outcome = match self.read_rule_variables(variables, &mut values).await {
                        Ok(o) => o,
                        Err(e) => {
                            let reason = format!("Failed to read variables: {}", e);
                            result.execution_graph.finish_node(
                                &current_id,
                                ExecutionNodeStatus::Failed,
                                Some("execution_error"),
                                Some(reason.clone()),
                            );
                            branch_errors.push(reason);
                            continue;
                        },
                    };
                    point_values.extend(outcome.point_values);
                    if !outcome.missing.is_empty() {
                        let reason = format!(
                            "Rule cycle skipped: variables unavailable: {}",
                            outcome.missing.join(", ")
                        );
                        result.execution_graph.finish_node(
                            &current_id,
                            ExecutionNodeStatus::Skipped,
                            Some("variables_unavailable"),
                            Some(reason.clone()),
                        );
                        branch_errors.push(reason);
                        continue;
                    }
                    let values_changed = outcome.values_changed;

                    // Snapshot values when entering this node (before executing actions)
                    let input_snapshot =
                        snapshot_or_reuse(&mut values_snapshot, &values, values_changed);

                    // Execute value assignments and collect actions for this node
                    let mut node_actions = Vec::new();
                    for assignment in assignments {
                        let variable = variables.iter().find(|v| v.name == assignment.variables);
                        if let Some(var) = variable {
                            let executed = self.execute_rule_change(var, assignment, &values).await;
                            node_actions.push(executed);
                            result.actions_executed.push(executed);
                        }
                    }

                    result.node_details.insert(
                        current_id.clone(),
                        NodeExecutionDetail {
                            node_type: "change",
                            input_values: input_snapshot,
                            condition_results: None,
                            matched_port: None,
                            actions: Some(node_actions),
                            terminal: wires.default.is_empty(),
                        },
                    );
                    if wires.default.is_empty() {
                        result.execution_graph.finish_node(
                            &current_id,
                            ExecutionNodeStatus::Executed,
                            Some("no_downstream"),
                            Some("No downstream node connected".to_string()),
                        );
                    } else {
                        let targets = result.execution_graph.activate_edges(
                            &current_id,
                            None,
                            wires.default.iter().cloned(),
                        );
                        queue.extend(targets);
                    }
                },
                RuleNode::Calculation {
                    variables,
                    rule: calculations,
                    wires,
                } => {
                    let targets = self
                        .handle_calculation_node(
                            &current_id,
                            variables,
                            calculations,
                            wires,
                            &mut values,
                            &mut point_values,
                            &mut values_snapshot,
                            &mut result,
                            &mut branch_errors,
                            rule.id,
                        )
                        .await;
                    if !targets.is_empty() {
                        let targets = result.execution_graph.activate_edges(
                            &current_id,
                            None,
                            targets.into_iter().map(String::from),
                        );
                        queue.extend(targets);
                    }
                },
                RuleNode::PeriodDelta {
                    input,
                    output,
                    period,
                    wires,
                } => {
                    let targets = self
                        .handle_period_delta_node(
                            &current_id,
                            input,
                            output,
                            period,
                            wires,
                            &mut values,
                            &mut point_values,
                            &mut values_snapshot,
                            &mut result,
                            &mut branch_errors,
                            rule.id,
                        )
                        .await;
                    if !targets.is_empty() {
                        let targets = result.execution_graph.activate_edges(
                            &current_id,
                            None,
                            targets.into_iter().map(String::from),
                        );
                        queue.extend(targets);
                    }
                },
            }
        }

        result.variable_values = Arc::new(values);
        result.point_values = Arc::new(point_values);
        result.success = branch_errors.is_empty();
        result.error = if branch_errors.is_empty() {
            None
        } else {
            Some(branch_errors.join("; "))
        };

        Ok(result)
    }

    /// Handle Calculation node: evaluate formulas and write results.
    ///
    /// Returns every wire target to continue to (empty if the node has none
    /// configured, or a formula error stopped this branch — see
    /// `branch_errors` for the latter). Errors are pushed to
    /// `branch_errors` instead of aborting the whole run: other branches
    /// keep going.
    #[allow(clippy::too_many_arguments)]
    async fn handle_calculation_node<'a>(
        &self,
        node_id: &str,
        variables: &[RuleVariable],
        calculations: &[CalculationRule],
        wires: &'a RuleWires,
        values: &mut HashMap<String, f64>,
        point_values: &mut HashMap<String, f64>,
        snapshot_cache: &mut Option<Arc<HashMap<String, f64>>>,
        result: &mut RuleExecutionResult,
        branch_errors: &mut Vec<String>,
        rule_id: i64,
    ) -> Vec<&'a str> {
        let outcome = match self.read_rule_variables(variables, values).await {
            Ok(o) => o,
            Err(e) => {
                let reason = format!("Failed to read variables: {}", e);
                result.execution_graph.finish_node(
                    node_id,
                    ExecutionNodeStatus::Failed,
                    Some("execution_error"),
                    Some(reason.clone()),
                );
                branch_errors.push(reason);
                return Vec::new();
            },
        };
        point_values.extend(outcome.point_values);
        if !outcome.missing.is_empty() {
            let reason = format!(
                "Calculation skipped: variables unavailable: {}",
                outcome.missing.join(", ")
            );
            result.execution_graph.finish_node(
                node_id,
                ExecutionNodeStatus::Skipped,
                Some("variables_unavailable"),
                Some(reason.clone()),
            );
            branch_errors.push(reason);
            return Vec::new();
        }
        let values_changed = outcome.values_changed;

        let input_snapshot = snapshot_or_reuse(snapshot_cache, values, values_changed);

        let calc_engine =
            CalcEngine::new(Arc::clone(&self.state_store), format!("rule_{}", rule_id));
        let mut node_actions = Vec::new();

        for calc in calculations {
            let calc_result = match calc_engine.evaluate(&calc.formula, values).await {
                Ok(v) => v,
                Err(e) => {
                    let reason = format!("Calc '{}' error: {}", calc.formula, e);
                    result.execution_graph.finish_node(
                        node_id,
                        ExecutionNodeStatus::Failed,
                        Some("execution_error"),
                        Some(reason.clone()),
                    );
                    branch_errors.push(reason);
                    return Vec::new();
                },
            };

            if let Some(var) = variables.iter().find(|v| v.name == calc.output) {
                let action = self.write_calculation_result(var, calc_result, calc).await;
                node_actions.push(action);
                result.actions_executed.push(action);
            }

            values.insert(calc.output.clone(), calc_result);
        }

        *snapshot_cache = None; // Values modified; invalidate cache
        result.node_details.insert(
            node_id.to_string(),
            NodeExecutionDetail {
                node_type: "calculation",
                input_values: input_snapshot,
                condition_results: None,
                matched_port: None,
                actions: Some(node_actions),
                terminal: wires.default.is_empty(),
            },
        );
        if wires.default.is_empty() {
            result.execution_graph.finish_node(
                node_id,
                ExecutionNodeStatus::Executed,
                Some("no_downstream"),
                Some("No downstream node connected".to_string()),
            );
        }

        wires.default.iter().map(String::as_str).collect()
    }

    /// Handle PeriodDelta node: calculate period delta and write result.
    /// See `handle_calculation_node` for the branch-error/continuation contract.
    #[allow(clippy::too_many_arguments)]
    async fn handle_period_delta_node<'a>(
        &self,
        node_id: &str,
        input: &RuleVariable,
        output: &RuleVariable,
        period: &str,
        wires: &'a RuleWires,
        values: &mut HashMap<String, f64>,
        point_values: &mut HashMap<String, f64>,
        snapshot_cache: &mut Option<Arc<HashMap<String, f64>>>,
        result: &mut RuleExecutionResult,
        branch_errors: &mut Vec<String>,
        rule_id: i64,
    ) -> Vec<&'a str> {
        let input_vars = vec![input.clone()];
        let outcome = match self.read_rule_variables(&input_vars, values).await {
            Ok(o) => o,
            Err(e) => {
                let reason = format!("Failed to read input variable: {}", e);
                result.execution_graph.finish_node(
                    node_id,
                    ExecutionNodeStatus::Failed,
                    Some("execution_error"),
                    Some(reason.clone()),
                );
                branch_errors.push(reason);
                return Vec::new();
            },
        };
        point_values.extend(outcome.point_values);
        if !outcome.missing.is_empty() {
            let reason = format!(
                "PeriodDelta skipped: input variable unavailable: {}",
                outcome.missing.join(", ")
            );
            result.execution_graph.finish_node(
                node_id,
                ExecutionNodeStatus::Skipped,
                Some("variables_unavailable"),
                Some(reason.clone()),
            );
            branch_errors.push(reason);
            return Vec::new();
        }
        let values_changed = outcome.values_changed;

        let input_snapshot = snapshot_or_reuse(snapshot_cache, values, values_changed);

        let input_value = match values.get(&input.name).copied() {
            Some(v) if v.is_finite() => v,
            Some(v) => {
                let reason = format!(
                    "PeriodDelta skipped: input variable '{}' is non-finite ({})",
                    input.name, v
                );
                result.execution_graph.finish_node(
                    node_id,
                    ExecutionNodeStatus::Skipped,
                    Some("invalid_input"),
                    Some(reason.clone()),
                );
                branch_errors.push(reason);
                return Vec::new();
            },
            None => {
                let reason = format!(
                    "PeriodDelta skipped: input variable '{}' unavailable after read",
                    input.name
                );
                result.execution_graph.finish_node(
                    node_id,
                    ExecutionNodeStatus::Skipped,
                    Some("variables_unavailable"),
                    Some(reason.clone()),
                );
                branch_errors.push(reason);
                return Vec::new();
            },
        };
        let calc_engine =
            CalcEngine::new(Arc::clone(&self.state_store), format!("rule_{}", rule_id));

        let state_key = format!(
            "{}:{}:{}",
            rule_id,
            input.instance.unwrap_or(0),
            input.point.unwrap_or(0)
        );
        let delta = match calc_engine
            .builtin()
            .period_delta(&state_key, input_value, period)
            .await
        {
            Ok(v) => v,
            Err(e) => {
                let reason = format!("period_delta error: {}", e);
                result.execution_graph.finish_node(
                    node_id,
                    ExecutionNodeStatus::Failed,
                    Some("execution_error"),
                    Some(reason.clone()),
                );
                branch_errors.push(reason);
                return Vec::new();
            },
        };

        let action = self.write_period_delta_result(output, delta, period).await;
        result.actions_executed.push(action);

        values.insert(output.name.clone(), delta);
        *snapshot_cache = None; // Invalidate cache

        result.node_details.insert(
            node_id.to_string(),
            NodeExecutionDetail {
                node_type: "periodDelta",
                input_values: input_snapshot,
                condition_results: None,
                matched_port: None,
                actions: Some(vec![action]),
                terminal: wires.default.is_empty(),
            },
        );
        if wires.default.is_empty() {
            result.execution_graph.finish_node(
                node_id,
                ExecutionNodeStatus::Executed,
                Some("no_downstream"),
                Some("No downstream node connected".to_string()),
            );
        }

        wires.default.iter().map(String::as_str).collect()
    }

    /// Read variables from RTDB with two-tier priority
    ///
    /// Priority order:
    /// 1. SharedMemory (~5μs) - cross-process mmap, highest priority
    /// 2. Redis (~1ms) - remote fallback
    ///
    /// Reads variable values from Redis Hash `inst:{id}:M` or `inst:{id}:A`
    async fn read_rule_variables(
        &self,
        variables: &[RuleVariable],
        values: &mut HashMap<String, f64>,
    ) -> Result<RuleReadOutcome> {
        let mut outcome = RuleReadOutcome::default();
        let keyspace = KeySpaceConfig::production_cached();

        // ★ Phase 1a: Try SHM first, collect Redis fallback requests
        // Group by Redis key for batched HMGET (reduces N calls to ~2 calls).
        // Each pending entry carries (var_name, field, instance_id, point_id)
        // so Phase 1b can also populate outcome.point_values when the value
        // came from Redis (not just SHM), keeping the scheduler's OnChange
        // last_value source consistent regardless of read path.
        type PendingVar = (String, String, u32, u32);
        let mut redis_requests: HashMap<(String, bool), Vec<PendingVar>> = HashMap::new();

        let shared_reader = self.shared_reader();
        for var in variables {
            // Skip formula variables in Phase 1 - calculated in Phase 2 after base variables
            if !var.formula.is_empty() {
                continue;
            }

            let var_name = var.name.clone();

            // Get instance ID (supports both "instance" and "instance_id" via serde alias)
            let instance_id = match var.instance {
                Some(id) => id,
                None => {
                    return Err(crate::error::RuleError::ExecutionError(format!(
                        "Variable '{}' is missing instance_id",
                        var_name
                    )));
                },
            };

            let point_type = var.point_type.as_deref().unwrap_or("measurement");
            let point = var.point.ok_or_else(|| {
                crate::error::RuleError::ExecutionError(format!(
                    "Variable '{}' is missing point_id",
                    var_name
                ))
            })?;

            let is_action = point_type == "action";

            // ★ Priority 1: SharedMemory (~5μs) - cross-process zero-copy
            if let Some(reader) = &shared_reader {
                let instance_type = if is_action { 1 } else { 0 };
                if let Some((val, _ts)) =
                    reader.get_instance(instance_id, instance_type, point, &self.routing_cache)
                {
                    if !val.is_finite() {
                        if is_action {
                            tracing::trace!(
                                "Action var {} from SHM is non-finite ({}) — leaving unset",
                                var_name,
                                val
                            );
                        } else {
                            tracing::warn!(
                                "Var {} from SHM is non-finite ({}) — rule will be skipped this cycle",
                                var_name,
                                val
                            );
                            outcome.missing.push(var_name);
                        }
                        continue;
                    }

                    // SharedMemory hit - fastest path.
                    // total_cmp avoids NaN != NaN busting the Arc snapshot every cycle.
                    let point_key = format!(
                        "{}:{}:{}",
                        if is_action { 'A' } else { 'M' },
                        instance_id,
                        point
                    );
                    outcome.point_values.insert(point_key, val);
                    outcome.values_changed |= values
                        .insert(var_name, val)
                        .is_none_or(|prev| prev.total_cmp(&val).is_ne());
                    continue;
                }
            }

            // SHM miss - queue for batched Redis fetch
            let key = if is_action {
                keyspace.instance_action_key(instance_id)
            } else {
                keyspace.instance_measurement_key(instance_id)
            };
            let field = precomputed::get_point_id_str_or_alloc(point).to_string();
            redis_requests.entry((key, is_action)).or_default().push((
                var_name,
                field,
                instance_id,
                point,
            ));
        }

        // ★ Phase 1b: Batched Redis fetch using HMGET (single RTT per key)
        for ((key, is_action), var_fields) in redis_requests {
            let fields: Vec<&str> = var_fields.iter().map(|(_, f, _, _)| f.as_str()).collect();
            match self.rtdb.hash_mget(&key, &fields).await {
                Ok(results) => {
                    for (i, (var_name, field, instance_id, point)) in
                        var_fields.into_iter().enumerate()
                    {
                        let parsed =
                            results
                                .get(i)
                                .and_then(|opt| opt.as_ref())
                                .and_then(|bytes| {
                                    let s = String::from_utf8_lossy(bytes);
                                    s.parse::<f64>().ok()
                                });
                        match parsed {
                            Some(val) if val.is_finite() => {
                                let point_key = format!(
                                    "{}:{}:{}",
                                    if is_action { 'A' } else { 'M' },
                                    instance_id,
                                    point
                                );
                                outcome.point_values.insert(point_key, val);
                                outcome.values_changed |= values
                                    .insert(var_name, val)
                                    .is_none_or(|prev| prev.total_cmp(&val).is_ne());
                            },
                            Some(val) if is_action => {
                                tracing::trace!(
                                    "Action var {} ({}:{}) is non-finite ({}) — leaving unset",
                                    var_name,
                                    key,
                                    field,
                                    val
                                );
                            },
                            Some(val) => {
                                tracing::warn!(
                                    "Var {}: {}:{} is non-finite ({}) — rule will be skipped this cycle",
                                    var_name,
                                    key,
                                    field,
                                    val
                                );
                                outcome.missing.push(var_name);
                            },
                            None if is_action => {
                                // Action point variables are write targets; "never
                                // written before" is the normal initial state. Don't
                                // treat as missing — the rule may write to them.
                                tracing::trace!(
                                    "Action var {} ({}:{}) not yet written — leaving unset",
                                    var_name,
                                    key,
                                    field
                                );
                            },
                            None => {
                                tracing::warn!(
                                    "Var {}: {}:{} unavailable — rule will be skipped this cycle",
                                    var_name,
                                    key,
                                    field
                                );
                                outcome.missing.push(var_name);
                            },
                        }
                    }
                },
                Err(e) => {
                    tracing::error!(
                        "Redis HMGET error for {} — variables marked missing: {}",
                        key,
                        e
                    );
                    // RPC failure on action keys is also "treat as unset" — we
                    // can't tell whether the field would have existed.
                    if !is_action {
                        for (var_name, _, _, _) in var_fields {
                            outcome.missing.push(var_name);
                        }
                    }
                },
            }
        }

        // ★ Phase 2: Calculate formula variables (depend on base variables)
        // Formula variables use RPN (Reverse Polish Notation) like ["X1", "X2", "+", 2, "*"]
        for var in variables {
            if var.formula.is_empty() {
                continue; // Skip non-formula variables (already handled above)
            }

            let var_name = var.name.clone();
            match evaluate_token_formula(&var.formula, values) {
                Some(result) => {
                    outcome.values_changed |= values.insert(var_name, result) != Some(result);
                },
                None => {
                    tracing::warn!(
                        "Formula variable '{}' could not be evaluated — rule will be skipped",
                        var_name
                    );
                    outcome.missing.push(var_name);
                },
            }
        }

        Ok(outcome)
    }

    /// Evaluate compact switch rules and return every wire target for the
    /// first matching branch, with matched condition and port.
    ///
    /// A branch's output port may fan out to more than one downstream node
    /// (the flow editor allows connecting one port to several cards) — all
    /// of them run, not just the first. An empty `Vec` means either no
    /// branch matched, or the matching branch has no wire configured; the
    /// caller treats both as a normal branch termination, not an error.
    ///
    /// Returns: (targets, matched_port, matched_condition_expression)
    fn evaluate_rule_switch_with_details<'a>(
        &self,
        rules: &[RuleSwitchBranch],
        wires: &'a HashMap<String, Vec<String>>,
        values: &HashMap<String, f64>,
    ) -> (Vec<&'a str>, Option<String>, Option<String>) {
        for rule in rules {
            if self.evaluate_flow_conditions(&rule.rule, values) {
                let condition_str = format_conditions(&rule.rule);
                let targets: Vec<&str> = wires
                    .get(&rule.name)
                    .map(|t| t.iter().map(String::as_str).collect())
                    .unwrap_or_default();
                return (targets, Some(rule.name.clone()), Some(condition_str));
            }
        }
        (Vec::new(), None, None)
    }

    /// Evaluate all switch conditions and return results for each branch
    ///
    /// This is used for debugging/visualization to show which conditions matched/failed
    fn evaluate_all_conditions(
        &self,
        rules: &[RuleSwitchBranch],
        values: &HashMap<String, f64>,
    ) -> Vec<ConditionResult> {
        rules
            .iter()
            .map(|rule| {
                let result = self.evaluate_flow_conditions(&rule.rule, values);
                let expression = format_conditions(&rule.rule);
                ConditionResult {
                    expression,
                    result,
                    port: rule.name.clone(),
                }
            })
            .collect()
    }

    /// Evaluate compact conditions
    fn evaluate_flow_conditions(
        &self,
        conditions: &[FlowCondition],
        values: &HashMap<String, f64>,
    ) -> bool {
        if conditions.is_empty() {
            return true;
        }

        let mut result = true;
        let mut pending_relation: Option<&str> = None;

        for cond in conditions {
            if cond.cond_type == "relation" {
                // Store relation for next condition
                pending_relation = cond.value.as_ref().and_then(|v| v.as_str());
                continue;
            }

            // Evaluate variable condition
            let cond_result = self.evaluate_flow_condition(cond, values);

            // Combine with previous result
            match pending_relation {
                Some("||") | Some("or") | Some("OR") => {
                    result = result || cond_result;
                },
                _ => {
                    // Default to AND
                    result = result && cond_result;
                },
            }
            pending_relation = None;
        }

        result
    }

    /// Evaluate a single compact condition
    fn evaluate_flow_condition(&self, cond: &FlowCondition, values: &HashMap<String, f64>) -> bool {
        let var_name = match &cond.variables {
            Some(name) => name,
            None => return false,
        };

        let operator = cond.operator.as_deref().unwrap_or("==");

        // Variable must exist in values, otherwise condition fails
        let left = match values.get(var_name) {
            Some(&v) => v,
            None => {
                tracing::warn!(
                    "Variable '{}' not found in values, condition fails",
                    var_name
                );
                return false;
            },
        };
        let right = match &cond.value {
            Some(v) => {
                if let Some(n) = v.as_f64() {
                    n
                } else if let Some(n) = v.as_i64() {
                    n as f64
                } else if let Some(s) = v.as_str() {
                    // Could be a variable reference - must exist if referenced
                    match values.get(s) {
                        Some(&v) => v,
                        None => match s.parse::<f64>() {
                            Ok(n) => n,
                            Err(_) => {
                                tracing::warn!("Variable '{}' not found and not a number", s);
                                return false;
                            },
                        },
                    }
                } else {
                    0.0
                }
            },
            None => 0.0,
        };

        match operator {
            "==" | "eq" => (left - right).abs() < f64::EPSILON,
            "!=" | "ne" => (left - right).abs() >= f64::EPSILON,
            ">" | "gt" => left > right,
            "<" | "lt" => left < right,
            ">=" | "gte" => left >= right,
            "<=" | "lte" => left <= right,
            _ => false,
        }
    }

    /// Execute a compact value change action
    async fn execute_rule_change(
        &self,
        variable: &RuleVariable,
        assignment: &RuleValueAssignment,
        values: &HashMap<String, f64>,
    ) -> ActionResult {
        // Resolve the value to write. No 0.0 fallback — silently writing 0
        // when an assignment references a missing variable would corrupt
        // control commands (e.g. "set Y = X1" when X1 is unavailable).
        let raw_value: f64 = if let Some(n) = assignment.value.as_f64() {
            n
        } else if let Some(n) = assignment.value.as_i64() {
            n as f64
        } else if let Some(s) = assignment.value.as_str() {
            // String form is either (a) a numeric literal or (b) a variable name.
            if let Ok(n) = s.parse::<f64>() {
                n
            } else if let Some(&v) = values.get(s) {
                v
            } else {
                tracing::warn!(
                    "Rule action skipped: assignment value '{}' is neither a numeric \
                     literal nor a known variable",
                    s
                );
                return action_skipped(variable, "unknown variable in assignment");
            }
        } else {
            tracing::warn!(
                "Rule action skipped: assignment value type unsupported: {:?}",
                assignment.value
            );
            return action_skipped(variable, "unsupported assignment value type");
        };

        let (instance_id, point, value, pt) =
            match validate_write_target(variable, raw_value, "A", "Rule action") {
                Ok(v) => v,
                Err(action) => return action,
            };
        self.write_to_point(instance_id, point, value, pt, "Rule action")
            .await
    }

    /// Write a validated value to the appropriate point (M or A) and build ActionResult
    async fn write_to_point(
        &self,
        instance_id: u32,
        point: u32,
        value: f64,
        pt: &'static str,
        context: &str,
    ) -> ActionResult {
        let success = match pt {
            "M" => self
                .write_measurement_point(instance_id, point, value)
                .await
                .is_ok(),
            "A" => {
                let point_str = precomputed::get_point_id_str_or_alloc(point);
                self.write_action_point(instance_id, point, &point_str, value, context)
                    .await
            },
            _ => {
                tracing::warn!("Unknown point type '{}' for {}", pt, context);
                false
            },
        };

        ActionResult {
            target_type: "instance",
            target_id: instance_id,
            point_type: pt,
            point_id: point,
            value,
            success,
        }
    }

    async fn write_action_point(
        &self,
        instance_id: u32,
        point: u32,
        point_str: &str,
        value: f64,
        context: &str,
    ) -> bool {
        let target =
            self.routing_cache
                .lookup_m2c_by_parts(instance_id, PointType::Adjustment, point);

        let Some(target) = target else {
            return match set_action_point_with_target(
                self.rtdb.as_ref(),
                instance_id,
                point_str,
                value,
                None,
            )
            .await
            {
                Ok(outcome) => outcome.routed,
                Err(e) => {
                    tracing::error!(
                        "{} write failed (instance_id={}, point_id={}): {}",
                        context,
                        instance_id,
                        point,
                        e
                    );
                    false
                },
            };
        };

        let value = match validate_action_value(instance_id, point_str, value) {
            Ok(value) => value,
            Err(e) => {
                tracing::error!(
                    "{} write rejected (instance_id={}, point_id={}): {}",
                    context,
                    instance_id,
                    point,
                    e
                );
                return false;
            },
        };
        let timestamp_ms = SystemTimeProvider.now_millis();
        let ctx = route_context_from_target(target, timestamp_ms);

        if !self.dispatch_action_to_comsrv(&ctx, value, context).await {
            return false;
        }

        match set_action_point_with_target_at(
            self.rtdb.as_ref(),
            instance_id,
            point_str,
            value,
            Some(target),
            timestamp_ms,
        )
        .await
        {
            Ok(outcome) => outcome.routed,
            Err(e) => {
                tracing::error!(
                    "{} commit failed after dispatch (instance_id={}, point_id={}): {}",
                    context,
                    instance_id,
                    point,
                    e
                );
                false
            },
        }
    }

    async fn dispatch_action_to_comsrv(
        &self,
        ctx: &voltage_routing::RouteContext,
        value: f64,
        context: &str,
    ) -> bool {
        // Reuse the shared ActionDispatch so generation checks, post-write
        // re-checks, and UDS reconnect signaling stay coherent with modsrv's
        // HTTP control path. Any rule firing after a comsrv restart will
        // trip the generation mismatch and trigger rebuild via the same
        // Notify that modsrv listens to.
        let Some(dispatch) = self.action_dispatch.as_ref() else {
            tracing::error!(
                "{} dispatch failed: ActionDispatch not configured for ch={} pt={} point={}",
                context,
                ctx.target_channel_id,
                ctx.target_point_type,
                ctx.target_point_id
            );
            return false;
        };

        match dispatch.dispatch(ctx, value).await {
            DispatchOutcome::Delivered | DispatchOutcome::Noop => true,
            DispatchOutcome::NoWriter => {
                tracing::error!(
                    "{} dispatch dropped: SHM writer unavailable (likely comsrv restart) for ch={} pt={} point={}",
                    context,
                    ctx.target_channel_id,
                    ctx.target_point_type,
                    ctx.target_point_id
                );
                false
            },
            DispatchOutcome::MirrorMiss { reason } => {
                tracing::error!(
                    "{} dispatch dropped ({}) for ch={} pt={} point={}",
                    context,
                    reason,
                    ctx.target_channel_id,
                    ctx.target_point_type,
                    ctx.target_point_id
                );
                false
            },
            DispatchOutcome::ShmOnly { reason } => {
                // SHM was written but comsrv likely did not see it (UDS
                // degraded). Surface as failure so the rule's success flag
                // reflects reality — the cooldown counter is gated on this.
                tracing::warn!(
                    "{} dispatch degraded ({}); UDS not delivered for ch={} pt={} point={}",
                    context,
                    reason,
                    ctx.target_channel_id,
                    ctx.target_point_type,
                    ctx.target_point_id
                );
                false
            },
        }
    }

    /// Write calculation result to instance point (M or A)
    async fn write_calculation_result(
        &self,
        variable: &RuleVariable,
        raw_value: f64,
        calc: &CalculationRule,
    ) -> ActionResult {
        let (instance_id, point, value, pt) = match validate_write_target(
            variable,
            raw_value,
            "M",
            &format!("Calc '{}'", calc.output),
        ) {
            Ok(v) => v,
            Err(action) => return action,
        };
        self.write_to_point(
            instance_id,
            point,
            value,
            pt,
            &format!("Calc '{}'", calc.output),
        )
        .await
    }

    /// Write period delta result to instance point (always measurement type)
    async fn write_period_delta_result(
        &self,
        variable: &RuleVariable,
        raw_value: f64,
        period: &str,
    ) -> ActionResult {
        let (instance_id, point, value, _pt) = match validate_write_target(
            variable,
            raw_value,
            "M",
            &format!("PeriodDelta({})", period),
        ) {
            Ok(v) => v,
            Err(action) => return action,
        };
        tracing::debug!(
            "PeriodDelta write: inst:{}:M:{} = {} (period={})",
            instance_id,
            point,
            value,
            period
        );
        self.write_to_point(
            instance_id,
            point,
            value,
            "M",
            &format!("PeriodDelta({})", period),
        )
        .await
    }

    /// Write directly to measurement point (no routing)
    ///
    /// Used by calculation nodes to write computed values back to measurement points.
    /// This enables use cases like energy accumulation (kWh from power readings).
    ///
    /// Uses precomputed point ID pool and ryu for zero-allocation formatting.
    async fn write_measurement_point(
        &self,
        instance_id: u32,
        point: u32,
        value: f64,
    ) -> Result<()> {
        let config = KeySpaceConfig::production();
        let key = config.instance_measurement_key(instance_id);
        let ts_key = config.instance_measurement_ts_key(instance_id);
        let point_str = precomputed::get_point_id_str_or_alloc(point);
        let value_bytes = voltage_rtdb::numfmt::f64_to_bytes(value);
        // Stamp ts in the same call as the value: OnChange triggers that
        // watch calculation outputs must see value + ts updated atomically
        // or the time deadband never expires.
        let now_ms = SystemTimeProvider.now_millis();
        let ts_bytes = voltage_rtdb::numfmt::i64_to_bytes(now_ms);

        self.rtdb
            .hash_set(&key, &point_str, value_bytes)
            .await
            .map_err(|e| crate::error::RuleError::ExecutionError(e.to_string()))?;
        self.rtdb
            .hash_set(&ts_key, &point_str, ts_bytes)
            .await
            .map_err(|e| crate::error::RuleError::ExecutionError(e.to_string()))?;

        tracing::debug!(
            "Calc write: inst:{}:M:{} = {} @{}",
            instance_id,
            point,
            value,
            now_ms
        );

        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
#[path = "executor_tests.rs"]
mod tests;
