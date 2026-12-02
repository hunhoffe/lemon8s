//! The code runner's metrics, in Prometheus's text format on a port of their own: how long each
//! sandbox took to start, and how each call ended, never naming a program, its output, or a key.

use std::time::Duration;

use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::encoding::text::encode;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::histogram::Histogram;
use prometheus_client::registry::{Registry, Unit};

const START_BUCKETS: [f64; 12] = [
    0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 5.0, 10.0, 20.0, 30.0, 60.0,
];

/// How a call ended: the program exited, ran out of time, didn't run, or found the runner busy.
pub const OUTCOMES: [&str; 4] = ["exited", "timed_out", "failed", "busy"];

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Ended {
    outcome: &'static str,
}

pub struct Metrics {
    registry: Registry,
    started: Histogram,
    calls: Family<Ended, Counter>,
}

impl Default for Metrics {
    fn default() -> Self {
        let started = Histogram::new(START_BUCKETS);
        let calls = Family::<Ended, Counter>::default();
        // At zero from the start, so a rate counts the first calls too.
        for outcome in OUTCOMES {
            drop(calls.get_or_create(&Ended { outcome }));
        }
        let mut root = Registry::default();
        let registry = root.sub_registry_with_prefix("l8s_code_runner");
        registry.register_with_unit(
            "sandbox_start",
            "Time from a sandbox's claim until it was ready to run a program",
            Unit::Seconds,
            started.clone(),
        );
        registry.register(
            "calls",
            "Calls by how they ended: exited, timed_out, failed (nothing ran), or busy",
            calls.clone(),
        );
        Self {
            registry: root,
            started,
            calls,
        }
    }
}

impl Metrics {
    pub fn started(&self, after: Duration) {
        self.started.observe(after.as_secs_f64());
    }

    pub fn ended(&self, outcome: &'static str) {
        self.calls.get_or_create(&Ended { outcome }).inc();
    }

    pub fn encode(&self) -> String {
        let mut text = String::new();
        if let Err(error) = encode(&mut text, &self.registry) {
            tracing::warn!(%error, "couldn't encode the metrics");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_by_outcome_and_sandbox_starts_are_counted_from_zero() {
        let metrics = Metrics::default();
        let before = metrics.encode();
        for outcome in OUTCOMES {
            assert!(
                before.contains(&format!(
                    "l8s_code_runner_calls_total{{outcome=\"{outcome}\"}} 0"
                )),
                "{before}"
            );
        }
        metrics.ended("exited");
        metrics.started(Duration::from_millis(1200));
        let after = metrics.encode();
        assert!(
            after.contains("l8s_code_runner_calls_total{outcome=\"exited\"} 1"),
            "{after}"
        );
        assert!(
            after.contains("l8s_code_runner_sandbox_start_seconds_count 1"),
            "{after}"
        );
        assert!(
            after.contains("l8s_code_runner_sandbox_start_seconds_bucket{le=\"1.5\"} 1"),
            "{after}"
        );
    }
}
