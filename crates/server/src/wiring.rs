//! Weave wiring validator — static checks over a set of loom manifests.
//!
//! **`LOOM-weave-no-orchestrator`.** Looms MUST discover each other through
//! manifests. No central orchestrator. This module validates the manifest set
//! as a graph: every consumed record type must come from a loom that produces
//! it or from an input owned outside the weave.
//!
//! **`LOOM-weave-reverify`.** Every loom MUST re-verify every record it
//! receives. No loom MUST trust an upstream's gate. A loom that consumes what
//! it produces would be re-ingesting its own output, so a self-loop is a
//! wiring fault rather than a valid edge.
//!
//! Everything here is pure: no network, no filesystem, no clock.

use std::collections::HashSet;

/// A loom's wiring declaration: the record types it reads and writes.
///
/// This is the subset of a full manifest that determines the weave's edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiringManifest {
    /// Human-readable loom name, e.g. `"dev-loom"`.
    pub name: String,
    /// Record types this loom reads.
    pub consumes: Vec<String>,
    /// Record types this loom writes.
    pub produces: Vec<String>,
}

/// Check a set of loom manifests for wiring faults.
///
/// Returns human-readable messages, in manifest order and then consumed-type
/// order. A message beginning with `"warning:"` is advisory; every other
/// message is an error.
///
/// Checks:
///
/// - **self-loop**: a loom consumes a type it also produces.
/// - **dangling input**: a consumed type is produced by no loom and is not
///   listed in `external_inputs`.
/// - **unreachable** (warning): a loom has no inputs, meaning no consumed type
///   is produced by any loom or supplied externally.
///
/// **`LOOM-weave-no-orchestrator`.** The manifests alone define the graph, so
/// this check needs no coordinator or live loom.
#[must_use]
pub fn check_wiring(manifests: &[WiringManifest], external_inputs: &[String]) -> Vec<String> {
    let external: HashSet<&str> = external_inputs.iter().map(String::as_str).collect();
    let produced: HashSet<&str> = manifests
        .iter()
        .flat_map(|manifest| manifest.produces.iter().map(String::as_str))
        .collect();

    let mut errors = Vec::new();

    for manifest in manifests {
        let mut has_input = false;

        for consumed in &manifest.consumes {
            if manifest.produces.iter().any(|value| value == consumed) {
                errors.push(format!(
                    "self-loop: loom '{}' consumes and produces '{}'",
                    manifest.name, consumed
                ));
            }

            let supplied_externally = external.contains(consumed.as_str());
            let supplied_by_loom = produced.contains(consumed.as_str());

            if supplied_externally || supplied_by_loom {
                has_input = true;
            } else {
                errors.push(format!(
                    "dangling input: loom '{}' consumes '{}', which no loom produces and which is not an external input",
                    manifest.name, consumed
                ));
            }
        }

        if !has_input {
            errors.push(format!(
                "warning: unreachable: loom '{}' has no inputs (no consumed type is produced by a loom or supplied externally)",
                manifest.name
            ));
        }
    }

    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(name: &str, consumes: &[&str], produces: &[&str]) -> WiringManifest {
        WiringManifest {
            name: name.to_string(),
            consumes: consumes.iter().map(|value| value.to_string()).collect(),
            produces: produces.iter().map(|value| value.to_string()).collect(),
        }
    }

    fn external(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    // -----------------------------------------------------------------------
    // **`LOOM-weave-no-orchestrator`.** Looms discover each other through
    // manifests. A complete manifest graph with no faults passes.
    // -----------------------------------------------------------------------

    /// **`LOOM-weave-no-orchestrator`.** A valid dev→ci weave passes: `dev`
    /// turns the external `work-item` into a `candidate`, and `ci` turns that
    /// `candidate` into a `finding`.
    #[test]
    fn looms_weave_valid_dev_to_ci_graph_passes() {
        let manifests = vec![
            manifest("dev-loom", &["work-item"], &["candidate"]),
            manifest("ci-loom", &["candidate"], &["finding"]),
        ];

        let errors = check_wiring(&manifests, &external(&["work-item"]));

        assert!(errors.is_empty(), "expected no wiring faults: {errors:?}");
    }

    /// **`LOOM-weave-no-orchestrator`.** A valid dev→ci weave has no oracle:
    /// each edge is justified solely by the consuming and producing manifests.
    #[test]
    fn looms_weave_valid_graph_needs_no_orchestrator() {
        let manifests = vec![
            manifest("dev-loom", &["work-item"], &["candidate"]),
            manifest("ci-loom", &["candidate"], &["finding"]),
        ];

        let errors = check_wiring(&manifests, &external(&["work-item"]));

        assert!(
            !errors.iter().any(|error| error.contains("orchestrator")),
            "wiring check must not depend on a central orchestrator: {errors:?}"
        );
        assert!(errors.is_empty(), "expected no wiring faults: {errors:?}");
    }

    // -----------------------------------------------------------------------
    // **`LOOM-weave-reverify`.** No loom trusts an upstream's gate; a loom
    // must not consume its own output as if it came from elsewhere.
    // -----------------------------------------------------------------------

    /// **`LOOM-weave-reverify`.** A loom that consumes a type it also produces
    /// is a self-loop and is rejected, even when the type is also external.
    #[test]
    fn looms_weave_self_loop_detected() {
        let manifests = vec![manifest("echo-loom", &["candidate"], &["candidate"])];

        let errors = check_wiring(&manifests, &external(&["candidate"]));

        assert!(
            errors
                .iter()
                .any(|error| error.contains("self-loop") && error.contains("echo-loom")),
            "expected a self-loop error naming the loom: {errors:?}"
        );
    }

    // -----------------------------------------------------------------------
    // **`LOOM-weave-no-orchestrator`.** Every edge must resolve through a
    // manifest that produces the consumed type.
    // -----------------------------------------------------------------------

    /// **`LOOM-weave-no-orchestrator`.** An edge with no producer and no
    /// external source is a dangling input.
    #[test]
    fn looms_weave_dangling_input_detected() {
        let manifests = vec![manifest("ci-loom", &["candidate"], &["finding"])];

        let errors = check_wiring(&manifests, &external(&[]));

        assert!(
            errors
                .iter()
                .any(|error| error.contains("dangling input") && error.contains("ci-loom")),
            "expected a dangling-input error naming the loom: {errors:?}"
        );
    }

    /// **`LOOM-weave-no-orchestrator`.** A type owned outside the weave is a
    /// valid input and is never reported as dangling.
    #[test]
    fn looms_weave_external_input_not_flagged() {
        let manifests = vec![manifest("dev-loom", &["work-item"], &["candidate"])];

        let errors = check_wiring(&manifests, &external(&["work-item"]));

        assert!(
            errors.is_empty(),
            "external input must not be flagged: {errors:?}"
        );
    }

    /// **`LOOM-weave-no-orchestrator`.** A loom with no inputs has no manifest
    /// edge into it and is reported as an unreachable warning.
    #[test]
    fn looms_weave_unreachable_loom_warned() {
        let manifests = vec![manifest("idle-loom", &[], &["finding"])];

        let errors = check_wiring(&manifests, &external(&[]));

        assert!(
            errors.iter().any(|error| error.contains("warning")
                && error.contains("unreachable")
                && error.contains("idle-loom")),
            "expected an unreachable warning naming the loom: {errors:?}"
        );
    }
}
