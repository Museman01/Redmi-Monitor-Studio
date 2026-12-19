//! Offline intent reconciliation for one synthetic display/audio target.
//! It has no device, transport, background task, or retry path.
use std::{collections::VecDeque, sync::Arc};

/// Synthetic target and active context identifiers; neither is an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextKey {
    pub target: u64,
    pub context: u64,
}

/// Instance- and generation-scoped context. A key alone is not a capability.
#[derive(Debug, Clone)]
pub struct Scope {
    key: ContextKey,
    identity: Arc<()>,
}

impl Scope {
    pub fn key(&self) -> ContextKey {
        self.key
    }
}

impl PartialEq for Scope {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.identity, &other.identity)
    }
}
impl Eq for Scope {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Backlight(u8),
    Volume(u8),
}

impl Intent {
    fn index(self) -> usize {
        match self {
            Self::Backlight(_) => 0,
            Self::Volume(_) => 1,
        }
    }

    fn value(self) -> u8 {
        match self {
            Self::Backlight(value) | Self::Volume(value) => value,
        }
    }

    fn valid(self) -> bool {
        match self {
            Self::Backlight(value) => (1..=100).contains(&value),
            Self::Volume(value) => value <= 100,
        }
    }

    fn observed(self, value: u8) -> Self {
        match self {
            Self::Backlight(_) => Self::Backlight(value),
            Self::Volume(_) => Self::Volume(value),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Overview,
    Picture,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateError {
    StaleScope,
    Exclusive,
    InvalidValue,
    CounterExhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ack {
    Accepted,
    Rejected,
    Indeterminate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Ignored,
    AwaitingObservation,
    Rejected,
    Indeterminate,
    Cancelled,
    Unverified,
    Confirmed(Intent),
    Mismatch(Intent),
}

/// Opaque receipt, correlated to exactly one synthetic attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    scope: Scope,
    id: u64,
}

/// Kept separate for surface projection: neither proposed nor accepted = observed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FieldView {
    pub observed: Option<u8>,
    pub active: Option<Intent>,
    pub queued: Option<Intent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub backlight: FieldView,
    pub volume: FieldView,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    Idle,
    Busy,
    MissingBaseline(Intent),
    AlreadyObserved(Intent),
    Attempt {
        source: Surface,
        intent: Intent,
        receipt: Receipt,
    },
}

/// A captured in-memory observation. Delivering it later does not make it new.
#[derive(Debug)]
pub struct Sample {
    scope: Scope,
    sequence: u64,
    fields: [Cell; 2],
    versions: [u64; 2],
    pending: [bool; 2],
}

#[derive(Debug, Clone, Copy, Default)]
struct Cell {
    value: Option<u8>,
    revision: u64,
}

#[derive(Default)]
struct Fixture {
    fields: [Cell; 2],
    sequence: u64,
}

impl Fixture {
    fn sample(&mut self) -> Result<u64, GateError> {
        let next = advance(self.sequence)?;
        self.sequence = next;
        Ok(next)
    }
}

fn advance(counter: u64) -> Result<u64, GateError> {
    counter.checked_add(1).ok_or(GateError::CounterExhausted)
}

#[derive(Clone, Copy)]
struct Entry {
    source: Surface,
    intent: Intent,
}

struct Active {
    entry: Entry,
    id: u64,
    revision: u64,
    barrier: Option<u64>,
}

/// Callers share one coordinator across surfaces. Exclusive access serializes all
/// transitions. At most one attempt and two queued (latest per field) intents exist.
pub struct Coordinator {
    scope: Scope,
    fixture: Fixture,
    observed: [Option<u8>; 2],
    last_sample: [u64; 2],
    versions: [u64; 2],
    queue: VecDeque<Entry>,
    active: Option<Active>,
    next_id: u64,
    exclusive: bool,
}

impl Coordinator {
    pub fn new(key: ContextKey) -> Self {
        Self {
            scope: Scope {
                key,
                identity: Arc::new(()),
            },
            fixture: Fixture::default(),
            observed: [None; 2],
            last_sample: [0; 2],
            versions: [0; 2],
            queue: VecDeque::new(),
            active: None,
            next_id: 0,
            exclusive: false,
        }
    }

    pub fn scope(&self) -> Scope {
        self.scope.clone()
    }

    /// Reconnection, even to the same key, invalidates all previous work.
    pub fn reset(&mut self, key: ContextKey) -> Scope {
        *self = Self::new(key);
        self.scope()
    }

    /// A transition into or out of exclusive mode cancels pending work and
    /// requires a fresh projection. It does not change the synthetic fixture.
    pub fn set_exclusive(&mut self, scope: &Scope, exclusive: bool) -> Result<Scope, GateError> {
        self.check_scope(scope)?;
        if self.exclusive != exclusive {
            let fixture = std::mem::take(&mut self.fixture);
            self.reset(self.scope.key);
            self.fixture = fixture;
            self.exclusive = exclusive;
        }
        Ok(self.scope())
    }

    /// Change the fixture state explicitly, independently of intent and ACK.
    /// Pass a field with no value to simulate unreadable state for that field.
    pub fn synthesize(
        &mut self,
        scope: &Scope,
        field: Intent,
        available: bool,
    ) -> Result<(), GateError> {
        self.check_scope(scope)?;
        if available && !field.valid() {
            return Err(GateError::InvalidValue);
        }
        let cell = &mut self.fixture.fields[field.index()];
        let value = available.then(|| field.value());
        if cell.value != value {
            *cell = Cell {
                revision: advance(cell.revision)?,
                value,
            };
        }
        Ok(())
    }

    pub fn enqueue(&mut self, scope: &Scope, source: Surface, intent: Intent) -> Result<(), GateError> {
        self.check_gate(scope)?;
        if !intent.valid() {
            return Err(GateError::InvalidValue);
        }
        let index = intent.index();
        self.versions[index] = advance(self.versions[index])?;
        let entry = Entry { source, intent };
        if let Some(slot) = self.queue.iter_mut().find(|item| item.intent.index() == index) {
            *slot = entry;
        } else {
            self.queue.push_back(entry);
        }
        Ok(())
    }

    /// Starts only an explicit, queued intent. Fresh fixture preflight must have
    /// a known value; an older projected observation is never used to act.
    pub fn start_next(&mut self, scope: &Scope) -> Result<Start, GateError> {
        self.check_gate(scope)?;
        if self.active.is_some() {
            return Ok(Start::Busy);
        }
        let Some(entry) = self.queue.front().copied() else {
            return Ok(Start::Idle);
        };
        let index = entry.intent.index();
        let current = self.fixture.fields[index];
        let start = match current.value {
            None => Start::MissingBaseline(entry.intent),
            Some(value) if value == entry.intent.value() => Start::AlreadyObserved(entry.intent),
            Some(_) => {
                self.next_id = advance(self.next_id)?;
                self.active = Some(Active {
                    entry,
                    id: self.next_id,
                    revision: current.revision,
                    barrier: None,
                });
                Start::Attempt {
                    source: entry.source,
                    intent: entry.intent,
                    receipt: Receipt { scope: self.scope(), id: self.next_id },
                }
            }
        };
        self.queue.pop_front();
        // Missing/equal preflight is itself a fresh fixture observation.
        // For an attempt, preserve only the known preflight value, not the intent.
        self.observed[index] = current.value;
        self.last_sample[index] = self.fixture.sequence;
        Ok(start)
    }

    /// ACK does not mutate the fixture, supply readback, or advance the queue.
    pub fn acknowledge(&mut self, receipt: &Receipt, ack: Ack) -> Progress {
        if !self.is_current(receipt) || self.active.as_ref().unwrap().barrier.is_some() {
            return Progress::Ignored;
        }
        match ack {
            Ack::Accepted => {
                self.active.as_mut().unwrap().barrier = Some(self.fixture.sequence);
                Progress::AwaitingObservation
            }
            Ack::Rejected => {
                self.active = None;
                Progress::Rejected
            }
            Ack::Indeterminate => {
                self.abandon();
                Progress::Indeterminate
            }
        }
    }

    pub fn capture(&mut self, scope: &Scope) -> Result<Sample, GateError> {
        self.check_gate(scope)?;
        Ok(Sample {
            scope: self.scope(),
            sequence: self.fixture.sample()?,
            fields: self.fixture.fields,
            versions: self.versions,
            pending: [self.pending(0), self.pending(1)],
        })
    }

    /// Publish an unsolicited fixture refresh only for unaffected fields.
    /// Refreshes cannot complete an attempt, enqueue an intent, or undo a
    /// newer observation, including on the untouched field.
    pub fn refresh(&mut self, sample: Sample) -> bool {
        if self.exclusive || self.scope != sample.scope {
            return false;
        }
        let mut applied = false;
        for index in 0..2 {
            if !sample.pending[index]
                && !self.pending(index)
                && sample.versions[index] == self.versions[index]
                && sample.sequence > self.last_sample[index]
            {
                self.observed[index] = sample.fields[index].value;
                self.last_sample[index] = sample.sequence;
                applied = true;
            }
        }
        applied
    }

    /// Reconcile using a separately captured, post-ACK observation only.
    /// Pre-ACK and foreign samples are ignored without consuming the attempt.
    /// A fresh sample with no newer field revision or value ends it unverified.
    pub fn reconcile(&mut self, receipt: &Receipt, sample: Sample) -> Progress {
        if !self.is_current(receipt) || sample.scope != self.scope {
            return Progress::Ignored;
        }
        let active = self.active.as_ref().unwrap();
        let Some(barrier) = active.barrier else {
            return Progress::Ignored;
        };
        if sample.sequence <= barrier {
            return Progress::Ignored;
        }
        let index = active.entry.intent.index();
        let intent = active.entry.intent;
        let cell = sample.fields[index];
        let Some(value) = cell.value.filter(|_| cell.revision > active.revision) else {
            self.abandon();
            return Progress::Unverified;
        };
        self.active = None;
        self.observed[index] = Some(value);
        self.last_sample[index] = sample.sequence;
        if value == intent.value() {
            Progress::Confirmed(intent)
        } else {
            Progress::Mismatch(intent.observed(value))
        }
    }

    /// End a currently valid attempt without retrying or changing fixture state.
    /// Use this when a synthetic observation is never delivered.
    pub fn cancel(&mut self, receipt: &Receipt) -> Progress {
        if !self.is_current(receipt) {
            return Progress::Ignored;
        }
        self.abandon();
        Progress::Cancelled
    }

    pub fn view(&self) -> View {
        let field = |index| FieldView {
            observed: self.observed[index],
            active: self.active.as_ref()
                .filter(|active| active.entry.intent.index() == index)
                .map(|active| active.entry.intent),
            queued: self.queue.iter()
                .find(|entry| entry.intent.index() == index)
                .map(|entry| entry.intent),
        };
        View { backlight: field(0), volume: field(1) }
    }

    fn check_scope(&self, scope: &Scope) -> Result<(), GateError> {
        if self.scope != *scope { Err(GateError::StaleScope) } else { Ok(()) }
    }

    fn check_gate(&self, scope: &Scope) -> Result<(), GateError> {
        self.check_scope(scope)?;
        if self.exclusive { Err(GateError::Exclusive) } else { Ok(()) }
    }

    fn pending(&self, index: usize) -> bool {
        self.active.as_ref().is_some_and(|active| active.entry.intent.index() == index)
            || self.queue.iter().any(|entry| entry.intent.index() == index)
    }

    fn is_current(&self, receipt: &Receipt) -> bool {
        receipt.scope == self.scope
            && self.active.as_ref().is_some_and(|active| active.id == receipt.id)
    }

    fn abandon(&mut self) {
        let index = self.active.take().unwrap().entry.intent.index();
        self.observed[index] = None;
        self.last_sample[index] = self.fixture.sequence;
    }
}
