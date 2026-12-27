use std::{
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sqlx::SqlitePool;
use tokio::{
    sync::{broadcast, mpsc, watch},
    time::{self, sleep_until},
};
use uuid::Uuid;

use crate::{
    protocol::{self, Codec, Reading, Request},
    smart_timer::{self, AttemptOptions, MovePacket, Timer},
    storage,
    trainer::{self, Trainer},
    trainer_store,
    transport::{Link, NOTIFY_UUID},
};

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Unavailable,
    Disconnected,
    Connecting,
    Streaming,
    Disconnecting,
    Error,
}

#[derive(Clone, Serialize)]
pub struct View {
    pub phase: Phase,
    pub message: String,
    pub stream_id: Option<String>,
    pub info: Option<Reading>,
    pub battery_percent: Option<u8>,
    pub state: Option<Reading>,
    pub state_pending: bool,
    pub move_packets: u64,
    pub live_moves: u64,
    pub missing_moves: u64,
    pub timer: smart_timer::View,
    pub trainer: trainer::View,
}

impl Default for View {
    fn default() -> Self {
        let mut view = Self {
            phase: Phase::Disconnected,
            message: "Cube disconnected".into(),
            stream_id: None,
            info: None,
            battery_percent: None,
            state: None,
            state_pending: false,
            move_packets: 0,
            live_moves: 0,
            missing_moves: 0,
            timer: smart_timer::View::default(),
            trainer: trainer::View::default(),
        };
        if !cfg!(windows) {
            let message = "Cube Bluetooth runs in the Windows app.";
            view.phase = Phase::Unavailable;
            view.message = message.into();
            view.timer.message = message.into();
        }
        view
    }
}

#[derive(Clone, Serialize)]
pub struct Telemetry {
    stream_id: String,
    received_at: String,
    host_monotonic_ns: i64,
    raw_hex: String,
    plaintext_hex: Option<String>,
    reading: Option<Reading>,
}

struct Session {
    stop: watch::Sender<bool>,
    commands: mpsc::Sender<Command>,
}

pub enum Command {
    ReadState,
    NewScramble(AttemptOptions),
    CancelTimer,
    NewTrainer(trainer::Plan),
    CancelTrainer,
}

pub struct Cube {
    pool: SqlitePool,
    session_id: Arc<RwLock<String>>,
    origin: Instant,
    session: Mutex<Option<Session>>,
    pub view: watch::Sender<View>,
    pub telemetry: broadcast::Sender<Telemetry>,
}

impl Cube {
    pub fn inspection_remaining_ms(&self, view: &View) -> Option<f64> {
        let now_ns = self.origin.elapsed().as_nanos().min(i64::MAX as u128) as i64;
        view.timer.inspection_remaining_ms(now_ns)
    }

    pub fn refresh_trainer_clock(&self, view: &mut trainer::View) {
        let now_ns = self.origin.elapsed().as_nanos().min(i64::MAX as u128) as i64;
        view.refresh_clock(now_ns);
    }

    pub fn new(pool: SqlitePool, session_id: Arc<RwLock<String>>) -> Arc<Self> {
        Arc::new(Self {
            pool,
            session_id,
            origin: Instant::now(),
            session: Mutex::new(None),
            view: watch::channel(View::default()).0,
            telemetry: broadcast::channel(256).0,
        })
    }

    pub fn start(self: &Arc<Self>) -> bool {
        let mut session = self.session.lock().expect("cube session mutex");
        if session.is_some() {
            return false;
        }
        let (stop, stop_signal) = watch::channel(false);
        let (commands, requests) = mpsc::channel(1);
        *session = Some(Session { stop, commands });
        self.view.send_replace(View {
            phase: Phase::Connecting,
            message: "Looking for the cube. Turn a face to wake it.".into(),
            ..View::default()
        });
        let cube = Arc::clone(self);
        tokio::spawn(async move {
            let result = cube.run(stop_signal, requests).await;
            let mut session = cube.session.lock().expect("cube session mutex");
            cube.view.send_modify(|view| {
                view.state_pending = false;
                view.battery_percent = None;
                if view.trainer.phase.active() {
                    view.trainer
                        .review("The cube disconnected. Solve it and start a new trainer attempt.");
                }
                if view.timer.phase.active() {
                    view.timer.phase = smart_timer::Phase::Review;
                    view.timer.message =
                        "The cube disconnected before the attempt was confirmed.".into();
                }
                match result {
                    Ok(()) => {
                        view.phase = Phase::Disconnected;
                        view.message = "Cube disconnected".into();
                    }
                    Err(error) => {
                        view.phase = Phase::Error;
                        view.message = format!("{error:#}");
                    }
                }
            });
            *session = None;
        });
        true
    }

    pub fn stop(&self) {
        if let Some(session) = self.session.lock().expect("cube session mutex").as_ref() {
            self.view.send_modify(|view| {
                view.phase = Phase::Disconnecting;
                view.message = "Disconnecting cube…".into();
            });
            session.stop.send_replace(true);
        }
    }

    pub fn request(&self, command: Command) -> bool {
        let guard = self.session.lock().expect("cube session mutex");
        let Some(session) = guard.as_ref() else {
            return false;
        };
        let view = self.view.borrow();
        view.phase == Phase::Streaming
            && match &command {
                Command::CancelTimer => view.timer.phase.active(),
                Command::CancelTrainer => view.trainer.phase.active(),
                _ => {
                    !view.state_pending
                        && !view.timer.phase.active()
                        && !view.trainer.phase.active()
                }
            }
            && session.commands.try_send(command).is_ok()
    }

    async fn run(
        &self,
        mut stop: watch::Receiver<bool>,
        requests: mpsc::Receiver<Command>,
    ) -> Result<()> {
        let codec = Codec::verified()?;
        let (link, notifications) = tokio::select! {
            _ = wait_for_stop(&mut stop) => return Ok(()),
            result = Link::connect(self.origin) => result?,
        };
        if *stop.borrow() {
            return Ok(());
        }
        let id = Uuid::new_v4().to_string();
        storage::begin_stream(&self.pool, &id).await?;
        self.view
            .send_modify(|view| view.stream_id = Some(id.clone()));
        let result = self
            .stream(&id, codec, &link, notifications, stop, requests)
            .await;
        drop(link);
        let end = storage::end_stream(
            &self.pool,
            &id,
            if result.is_ok() {
                "disconnected"
            } else {
                "error"
            },
        )
        .await;
        result.and(end)
    }

    async fn stream(
        &self,
        id: &str,
        codec: Codec,
        link: &Link,
        mut notifications: mpsc::UnboundedReceiver<crate::transport::Notification>,
        mut stop: watch::Receiver<bool>,
        mut requests: mpsc::Receiver<Command>,
    ) -> Result<()> {
        if *stop.borrow() {
            return Ok(());
        }
        link.send(&codec.request(Request::Info)?)
            .await
            .context("initializing the cube")?;
        let mut initialized = false;
        let mut timer = Timer::default();
        let mut trainer = Trainer::default();
        let mut last_counter = None;
        let mut pending = Some(time::Instant::now() + Duration::from_secs(8));
        let mut connection_check = time::interval(Duration::from_secs(2));
        connection_check.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = wait_for_stop(&mut stop) => return Ok(()),
                _ = connection_check.tick() => ensure!(link.connected()?, "cube disconnected"),
                _ = wait_for_deadline(pending) => {
                    ensure!(initialized, "no Cube Info response arrived");
                    pending = None;
                    if trainer.view.phase.active() {
                        trainer.view.review("The cube did not confirm the state. Solve it and try again.");
                    }
                    if matches!(timer.view.phase, smart_timer::Phase::ReadingStart | smart_timer::Phase::CheckingScramble | smart_timer::Phase::CheckingFinish) {
                        timer.review("No state reply arrived. The attempt was not saved.");
                    }
                    self.view.send_modify(|view| {
                        view.state_pending = false;
                        view.message = "No cube state reply arrived. You can request it again.".into();
                        view.timer = timer.view.clone();
                        view.trainer = trainer.view.clone();
                    });
                }
                Some(command) = requests.recv(), if initialized => {
                    match command {
                        Command::CancelTimer => {
                            timer.cancel();
                            self.view.send_modify(|view| view.timer = timer.view.clone());
                            continue;
                        }
                        Command::CancelTrainer => {
                            trainer = Trainer::default();
                            self.view.send_modify(|view| view.trainer = trainer.view.clone());
                            continue;
                        }
                        _ if pending.is_some() || timer.view.phase.active() || trainer.view.phase.active() => continue,
                        Command::NewScramble(options) => timer.begin(&smart_timer::practice_scramble(), options),
                        Command::NewTrainer(plan) => {
                            trainer.begin(plan);
                            self.view.send_modify(|view| view.trainer = trainer.view.clone());
                        }
                        Command::ReadState => {}
                    }
                    pending = Some(self.request_snapshot(link, &codec, &timer).await?);
                }
                notification = notifications.recv() => {
                    let packet = notification.context("cube notification stream ended")?;
                    let plaintext = codec.decrypt(&packet.bytes).ok();
                    let reading = plaintext.as_ref().and_then(|bytes| {
                        let mut counter = if initialized { last_counter } else { None };
                        let reading = protocol::decode(bytes, &mut counter).ok();
                        if initialized { last_counter = counter; }
                        reading
                    });
                    let packet_id = storage::record_packet(&self.pool, id, storage::Packet {
                        utc: &packet.utc, elapsed_ns: packet.elapsed, characteristic: NOTIFY_UUID.into(),
                        raw: &packet.bytes, plaintext: plaintext.as_ref(), reading: reading.as_ref(),
                    }).await?;

                    match &reading {
                        Some(info @ Reading::Info { model, hardware, firmware }) if !initialized => {
                            ensure!(model == protocol::MODEL, "unexpected cube model {model:?}");
                            storage::record_info(&self.pool, hardware, firmware).await?;
                            initialized = true;
                            pending = None;
                            self.view.send_modify(|view| {
                                view.phase = Phase::Streaming;
                                view.message = "Streaming cube data".into();
                                view.info = Some(info.clone());
                            });
                            let battery_request = codec.request(Request::Battery)?;
                            let result = tokio::select! {
                                _ = wait_for_stop(&mut stop) => return Ok(()),
                                result = link.send(&battery_request) => result,
                            };
                            if let Err(error) = result {
                                tracing::warn!(%error, "requesting cube battery level failed");
                            }
                        }
                        Some(Reading::Battery { percent }) => {
                            self.view.send_if_modified(|view| {
                                if view.battery_percent == Some(*percent) {
                                    return false;
                                }
                                view.battery_percent = Some(*percent);
                                true
                            });
                        }
                        Some(state @ Reading::State { facelets, counter, .. }) if initialized => {
                            if pending.take().is_some() {
                                if trainer.view.phase.active() {
                                    let anchoring = trainer.view.phase == trainer::Phase::CheckingStart;
                                    if let Some(attempt) = trainer.snapshot(facelets, *counter, packet.elapsed) {
                                        match trainer_store::save(&self.pool, attempt).await {
                                            Ok(()) => trainer.saved(),
                                            Err(error) => {
                                                tracing::error!(%error, "saving trainer attempt failed");
                                                trainer.view.review("The attempt was verified, but could not be saved to SQLite.");
                                            }
                                        }
                                    }
                                    if anchoring && trainer.view.phase == trainer::Phase::Setup { last_counter = Some(*counter); }
                                } else {
                                    let anchoring = timer.view.phase == smart_timer::Phase::ReadingStart;
                                    if let Some(solve) = timer.snapshot(facelets, *counter, packet.elapsed) {
                                        let session_id = self.session_id.read().expect("session id lock").clone();
                                        match storage::save_smart_for_session(&self.pool, id, solve, &session_id).await {
                                            Ok(id) => timer.saved(id),
                                            Err(error) => {
                                                tracing::error!(%error, "saving verified smart solve failed");
                                                timer.review("The solve was verified, but could not be saved to SQLite. Raw packets remain in the cube stream.");
                                            }
                                        }
                                    }
                                    if anchoring && timer.view.phase == smart_timer::Phase::Scrambling { last_counter = Some(*counter); }
                                }
                            }
                            self.view.send_modify(|view| {
                                view.state_pending = false;
                                view.state = Some(state.clone());
                                view.message = "Cube state received".into();
                                view.timer = timer.view.clone();
                                view.trainer = trainer.view.clone();
                            });
                        }
                        Some(Reading::Moves { counter, turns, missing, first, .. }) if initialized => {
                            let packet_view = MovePacket { counter: *counter, turns, missing: *missing,
                                received_at: &packet.utc, received_ns: packet.elapsed, packet_id };
                            let needs_snapshot = if trainer.view.phase.active() {
                                trainer.observe(packet_view)
                            } else {
                                timer.observe(packet_view)
                            };
                            self.view.send_modify(|view| {
                                view.move_packets += 1;
                                if !first { view.live_moves += turns.iter().filter(|turn| turn.notation.is_some()).count() as u64; }
                                view.missing_moves += *missing as u64;
                                view.timer = timer.view.clone();
                                view.trainer = trainer.view.clone();
                            });
                            if needs_snapshot { pending = Some(self.request_snapshot(link, &codec, &timer).await?); }
                        }
                        _ => {}
                    }
                    let _ = self.telemetry.send(Telemetry { stream_id: id.into(), received_at: packet.utc,
                        host_monotonic_ns: packet.elapsed, raw_hex: hex::encode(packet.bytes),
                        plaintext_hex: plaintext.map(hex::encode), reading: reading.filter(|_| initialized) });
                }
            }
        }
    }

    async fn request_snapshot(
        &self,
        link: &Link,
        codec: &Codec,
        timer: &Timer,
    ) -> Result<time::Instant> {
        self.view.send_modify(|view| {
            view.state_pending = true;
            view.state = None;
            view.message = "Waiting for cube state…".into();
            view.timer = timer.view.clone();
        });
        link.send(&codec.request(Request::State)?)
            .await
            .context("requesting cube state")?;
        Ok(time::Instant::now() + Duration::from_secs(8))
    }
}

async fn wait_for_deadline(deadline: Option<time::Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

pub async fn wait_for_stop(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|value| *value).await;
}
