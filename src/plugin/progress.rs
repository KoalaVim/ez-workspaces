//! Optional progress sink for plugin runs. A background job installs one to
//! publish "which plugin is running and what it last said" to its record;
//! everywhere else reports go nowhere.

use std::sync::OnceLock;

type Sink = Box<dyn Fn(&str) + Send + Sync>;

static SINK: OnceLock<Sink> = OnceLock::new();

/// Install the process-wide sink (first call wins).
pub fn set_sink(sink: impl Fn(&str) + Send + Sync + 'static) {
    let _ = SINK.set(Box::new(sink));
}

/// Report a progress line, if anyone listens.
pub fn report(line: &str) {
    if let Some(sink) = SINK.get() {
        sink(line);
    }
}
