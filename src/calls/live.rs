//! A call in progress, drivable from an interface.
//!
//! The diagnostic probe in [`super`] prints and blocks; here the call lives in
//! a task and is driven from outside: you join, you mute, you hang up. The
//! state is read without blocking, because the graphics thread reads it on
//! every frame.

use crate::auth::Credentials;
use crate::calls::session::{Devices, MediaSession};
use crate::calls::signaling::{SignalingClient, frame_type, slack_user_from_external_id};
use anyhow::{Context, Result};
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{info, warn};

/// What you can ask of a call in progress.
enum Cmd {
    ToggleMute,
    /// Send an emoji reaction, by Slack name.
    React(String),
    /// Raise or lower our hand.
    ToggleHand,
    ToggleScreenShare(Option<u32>),
    HangUp,
}

/// What a `huddle_invite` carries to get into the call without the
/// conversation: the room's id and the media block Slack made for us.
///
/// Invited as a guest into a conversation that is not ours (a DM between two
/// other people), `rooms.join` on that conversation answers
/// `permission_denied` (#61). The room is still ours to enter: by its id, or
/// with the invite's own meeting and attendee.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// The room, the invite's `call_id`.
    pub room: String,
    /// The invite's `free_willy` block (`meeting` and `attendee`), if any.
    pub free_willy: Option<serde_json::Value>,
}

impl Invite {
    /// The invite's media in the shape of `rooms.join`'s `call`.
    fn as_call(&self) -> Option<serde_json::Value> {
        let fw = self.free_willy.clone()?;
        Some(serde_json::json!({ "call_id": self.room, "free_willy": fw }))
    }
}

/// How the call is doing, for whoever draws it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CallStatus {
    /// The channel it is open on.
    pub channel: String,
    /// Connected and working.
    pub connected: bool,
    pub muted: bool,
    /// How many seconds it has been running.
    pub seconds: u64,
    /// If it ended badly, why.
    pub error: Option<String>,
    /// The task has closed everything: the call can be forgotten.
    pub finished: bool,
    /// Somebody is sharing their screen.
    pub screen_on: bool,
    /// Who is sharing, when the id can be read: the SFU does not always put
    /// a user in the field it should be in.
    pub sharing: Option<String>,
    /// We are publishing our own screen.
    pub sharing_own: bool,
    /// Who is talking right now, as a Slack user id. It comes from the SFU's
    /// audio metadata (the loudest unmuted stream) and drives the highlight
    /// around the speaker's avatar.
    pub speaker: Option<String>,
    /// Our own microphone level (0..100): the SFU does not report our track,
    /// so it is measured locally to highlight ourselves while we talk.
    pub self_level: u32,
    /// The other participants who are muted, as Slack user ids. Ourselves:
    /// see `muted`.
    pub muted_users: std::collections::BTreeSet<String>,
    /// Reactions sent in the last few seconds, ours included, newest last:
    /// they float over the sender's tile and then fade.
    pub reactions: Vec<HuddleReaction>,
    /// Whose hand is up, ourselves included.
    pub raised_hands: std::collections::BTreeSet<String>,
}

/// One emoji reaction in a huddle.
#[derive(Debug, Clone, PartialEq)]
pub struct HuddleReaction {
    pub user: String,
    /// Slack's name for it (`+1`, `heart`, a custom one).
    pub emoji: String,
    pub at: std::time::Instant,
}

/// How long a reaction stays on screen.
pub const REACTION_TTL: std::time::Duration = std::time::Duration::from_secs(4);

/// Applies something a participant did to the call status.
fn apply_incoming(st: &mut CallStatus, ev: crate::calls::huddle_data::Incoming) {
    use crate::calls::huddle_data::Incoming;
    match ev {
        Incoming::Reaction { user, emoji } => st.reactions.push(HuddleReaction {
            user,
            emoji,
            at: std::time::Instant::now(),
        }),
        Incoming::Hand { user, raised: true } => {
            st.raised_hands.insert(user);
        }
        Incoming::Hand {
            user,
            raised: false,
        } => {
            st.raised_hands.remove(&user);
        }
    }
}

/// Applies an `AUDIO_STREAM_ID_INFO` frame to what we know of each audio
/// stream: who it is, and whether it is muted.
///
/// The first entry for a stream names the person (`external_user_id`) and
/// carries its mute state; later ones — a mute toggle — carry the stream id and
/// `muted` only, so the person has to be remembered from the first.
fn apply_stream_info(
    streams: &[crate::calls::signaling::chime::SdkAudioStreamIdInfo],
    users: &mut std::collections::HashMap<u32, String>,
    muted: &mut std::collections::HashMap<u32, bool>,
) {
    for st in streams {
        let Some(id) = st.audio_stream_id else {
            continue;
        };
        if st.dropped.unwrap_or(false) {
            users.remove(&id);
            muted.remove(&id);
            continue;
        }
        if let Some(u) = st
            .external_user_id
            .as_deref()
            .and_then(slack_user_from_external_id)
        {
            // `external_user_id` is `<team>-<call>-<user>`: stored whole, the
            // speaker never matched a participant and the green ring never lit.
            users.insert(id, u.to_string());
        }
        if let Some(m) = st.muted {
            muted.insert(id, m);
        }
    }
}

/// The people whose stream is muted.
fn muted_users(
    users: &std::collections::HashMap<u32, String>,
    muted: &std::collections::HashMap<u32, bool>,
) -> std::collections::BTreeSet<String> {
    muted
        .iter()
        .filter(|(_, m)| **m)
        .filter_map(|(id, _)| users.get(id).cloned())
        .collect()
}

/// A live call.
///
/// The media runs on a thread of its own: cpal's audio streams are bound to the
/// thread that opened them and cannot be moved. Hence commands over a channel
/// instead of direct calls.
pub struct Call {
    status: Arc<RwLock<CallStatus>>,
    /// The last picture of the shared screen.
    ///
    /// A watch channel and not a queue: a frame that arrives while the window
    /// is drawing the previous one is of no interest, only the newest is. On
    /// a slow link it is the difference between falling behind and skipping.
    screen: tokio::sync::watch::Receiver<Option<Arc<crate::calls::screen::Picture>>>,
    cmds: tokio::sync::mpsc::UnboundedSender<Cmd>,
    /// Hang up: it is raised and the loop sees it on the next turn.
    ///
    /// It sits beside the channel on purpose. Whoever hangs up often lets go of the
    /// call straight afterwards, and with it the end of the channel: a queued
    /// command might never be read. A shared flag is not.
    hangup: Arc<std::sync::atomic::AtomicBool>,
}

impl Call {
    /// Joins the channel's call and stays in it until you hang up.
    ///
    /// It returns as soon as the room is created: the rest — signaling, media,
    /// audio — goes on in a task, and is followed through [`Call::status`].
    pub async fn join(
        creds: Credentials,
        channel_id: String,
        devices: Devices,
        invite: Option<Invite>,
    ) -> Result<Self> {
        let api = crate::api::Client::new(creds.clone());
        // A guest cannot join through a conversation that is not theirs: on a
        // refusal, the room itself, then the invite's own media (#61). Only on
        // a refusal: an answer that names a room must not be left dangling
        // for another one.
        let call = match (api.rooms_join(&channel_id, "", false).await, invite) {
            (Ok(resp), _) => resp.get("call").cloned().unwrap_or(serde_json::Value::Null),
            (Err(e), Some(inv)) if is_refusal(&e) => {
                info!("rooms.join on {channel_id} refused ({e:#}): trying the invite's room");
                join_from_invite(&api, &inv)
                    .await
                    .ok_or(e)
                    .context("room creation failed")?
            }
            (Err(e), _) => return Err(e).context("room creation failed"),
        };
        let fw = call
            .get("free_willy")
            .cloned()
            .context("this call does not use the Chime backend")?;

        let pick = |obj: Option<&serde_json::Value>, keys: &[&str]| -> Option<String> {
            let o = obj?;
            keys.iter()
                .find_map(|k| o.get(k))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        };
        let placement = fw.get("meeting").and_then(|m| m.get("MediaPlacement"));
        let signaling_url =
            pick(placement, &["SignalingUrl", "signalingUrl"]).context("SignalingUrl missing")?;
        let audio_host =
            pick(placement, &["AudioHostUrl", "audioHostUrl"]).context("AudioHostUrl missing")?;
        let attendee_id = pick(fw.get("attendee"), &["AttendeeId", "attendeeId"])
            .context("AttendeeId missing")?;
        let join_token =
            pick(fw.get("attendee"), &["JoinToken", "joinToken"]).context("JoinToken missing")?;
        // Who we are in the room, for the raised hand (it names the room and
        // the person). The server's own name for us, `<team>-<room>-<user>`,
        // first: it is what everyone else checks the hand against. The login
        // can leave the credentials' user id empty.
        let external = pick(fw.get("attendee"), &["ExternalUserId", "externalUserId"]);
        let (ext_room, ext_user) = external
            .as_deref()
            .and_then(room_and_user_from_external_id)
            .unzip();
        let room_id = ext_room
            .or_else(|| pick(Some(&call), &["call_id"]).filter(|r| !r.is_empty()))
            .unwrap_or_default();
        let user = ext_user
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| creds.user_id.clone());
        tracing::info!(room = %room_id, user = %user, "call: who we are in the room");
        let me = Me {
            room: room_id,
            user,
            attendee: attendee_id.clone(),
        };

        let status = Arc::new(RwLock::new(CallStatus {
            channel: channel_id.clone(),
            ..Default::default()
        }));
        let (cmds, rx) = tokio::sync::mpsc::unbounded_channel();
        let (screen_tx, screen) = tokio::sync::watch::channel(None);
        let hangup = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let task_hangup = hangup.clone();
        let task_status = status.clone();
        std::thread::spawn(move || {
            // A runtime of its own, and multi-threaded: the media session lives
            // on this thread (the cpal streams are bound to it), but the tasks
            // it spawns — encode, receive, video decode — must run on separate
            // workers. On a single-threaded runtime a busy video share starved
            // the audio receive, which then stalled and broke.
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    warn!("call runtime not created: {e}");
                    return;
                }
            };
            rt.block_on(async move {
                let outcome = run(
                    &me,
                    &signaling_url,
                    &join_token,
                    &attendee_id,
                    &audio_host,
                    &devices,
                    &task_status,
                    rx,
                    &task_hangup,
                    screen_tx,
                )
                .await;
                let mut s = task_status.write().await;
                s.connected = false;
                s.finished = true;
                if let Err(e) = outcome {
                    warn!("call ended: {e:#}");
                    s.error = Some(format!("{e:#}"));
                }
            });
        });

        Ok(Call {
            status,
            cmds,
            hangup,
            screen,
        })
    }

    /// The current state, without blocking whoever is drawing.
    pub fn status(&self) -> Option<CallStatus> {
        self.status.try_read().ok().map(|s| s.clone())
    }

    /// The last picture of the shared screen.
    ///
    /// The same `Arc` comes back until a new frame arrives, so whoever draws
    /// can tell by the pointer whether it is worth uploading a texture again:
    /// a screen at 15 fps against a window that redraws far more often would
    /// otherwise mean uploading the same picture to the GPU all day.
    pub fn screen(&self) -> Option<Arc<crate::calls::screen::Picture>> {
        self.screen.borrow().clone()
    }

    /// Toggles the microphone mute.
    pub fn toggle_mute(&self) {
        let _ = self.cmds.send(Cmd::ToggleMute);
    }

    /// Sends an emoji reaction (by Slack name) to everyone in the call.
    pub fn react(&self, emoji: &str) {
        let _ = self.cmds.send(Cmd::React(emoji.to_string()));
    }

    /// Raises our hand, or lowers it.
    pub fn toggle_hand(&self) {
        let _ = self.cmds.send(Cmd::ToggleHand);
    }

    /// Starts or stops publishing our own screen.
    pub fn toggle_screen_share(&self, display_id: Option<u32>) {
        let _ = self.cmds.send(Cmd::ToggleScreenShare(display_id));
    }

    /// Hangs up.
    pub fn hang_up(&self) {
        tracing::info!("hang-up requested");
        self.hangup
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = self.cmds.send(Cmd::HangUp);
    }
}

const SPEAKER_VOLUME_THRESHOLD: u32 = 10;

/// Whether Slack answered and said no to the conversation, as it does to a
/// guest (#61). The network failing, a rate limit, a broken session or a
/// fault on Slack's side stay the error they are.
fn is_refusal(e: &anyhow::Error) -> bool {
    const NOT_A_REFUSAL: [&str; 6] = [
        "ratelimited",
        "invalid_auth",
        "not_authed",
        "account_inactive",
        "internal_error",
        "fatal_error",
    ];
    let text = format!("{e:#}");
    text.contains("Slack API ") && !NOT_A_REFUSAL.iter().any(|c| text.contains(c))
}

/// Gets into an invited room without its conversation: `rooms.join` by the
/// room's id, else the media the invite came with. `None` if neither works.
async fn join_from_invite(api: &crate::api::Client, inv: &Invite) -> Option<serde_json::Value> {
    if !inv.room.is_empty() {
        match api.rooms_join_room(&inv.room).await {
            Ok(resp) => match resp.get("call").filter(|c| c.get("free_willy").is_some()) {
                Some(call) => return Some(call.clone()),
                None => warn!("rooms.join by room id: no media in the answer"),
            },
            Err(e) => warn!("rooms.join by room id refused: {e:#}"),
        }
    }
    let call = inv.as_call();
    if call.is_some() {
        info!("joining with the media from the invite");
    }
    call
}

/// The room and the user out of a Chime external id, `<team>-<room>-<user>`.
fn room_and_user_from_external_id(ext: &str) -> Option<(String, String)> {
    let mut parts = ext.split('-');
    let (_team, room, user) = (parts.next()?, parts.next()?, parts.next()?);
    (parts.next().is_none() && !room.is_empty() && !user.is_empty())
        .then(|| (room.to_string(), user.to_string()))
}

/// Ourselves in the room: what our reactions and raised hand carry.
struct Me {
    room: String,
    user: String,
    attendee: String,
}

/// The call's life cycle: signaling, media, and the traffic that keeps
/// the session alive.
#[allow(clippy::too_many_arguments)]
async fn run(
    me: &Me,
    signaling_url: &str,
    join_token: &str,
    attendee_id: &str,
    audio_host: &str,
    devices: &Devices,
    status: &Arc<RwLock<CallStatus>>,
    mut cmds: tokio::sync::mpsc::UnboundedReceiver<Cmd>,
    hangup: &Arc<std::sync::atomic::AtomicBool>,
    screen_tx: tokio::sync::watch::Sender<Option<Arc<crate::calls::screen::Picture>>>,
) -> Result<()> {
    let mut sig = SignalingClient::connect(signaling_url, join_token)
        .await
        .context("signaling unreachable")?;
    let (ack, _early) = sig.join().await.context("JOIN rejected")?;

    let screen_reset = screen_tx.clone();
    let session = MediaSession::negotiate(
        &mut sig,
        &ack,
        attendee_id,
        audio_host,
        false,
        None,
        devices,
        Some(screen_tx),
    )
    .await
    .context("media negotiation failed")?;
    session
        .wait_connected(std::time::Duration::from_secs(20))
        .await
        .context("the media did not connect")?;

    info!("call connected");
    status.write().await.connected = true;

    let started = tokio::time::Instant::now();
    let mut ping_timer = tokio::time::interval(std::time::Duration::from_millis(
        crate::calls::signaling::PING_INTERVAL_MS,
    ));
    ping_timer.tick().await;
    // The server closes whoever stays silent: the official client sends
    // metrics every second, and without them the session dies in a few seconds.
    let mut metrics = tokio::time::interval(std::time::Duration::from_secs(1));
    metrics.tick().await;
    // Our own mic level, read often enough for the speaker highlight to follow.
    let mut level_timer = tokio::time::interval(std::time::Duration::from_millis(150));
    level_timer.tick().await;
    let mut ping_id: u32 = 0;
    // Who we currently believe is sharing: it keeps us from renegotiating on
    // every index, and those arrive several times a second.
    let mut watching: Option<u32> = None;
    let mut last_kbps: Option<u32> = None;
    // audio stream id -> Slack user id, from the SFU's `audioStreamIdInfo`:
    // the audio metadata only names streams, and this is what turns a stream
    // back into a person.
    let mut stream_users: std::collections::HashMap<u32, String> = std::collections::HashMap::new();
    let mut stream_muted: std::collections::HashMap<u32, bool> = std::collections::HashMap::new();
    // Our own publishing session, when one is running. It lives here, on the
    // call's dedicated thread, together with its encoder and second runtime
    // resources.
    #[cfg(feature = "vp8")]
    let mut content: Option<crate::calls::screen_send::ContentShare> = None;

    loop {
        if hangup.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        tokio::select! {
            Some(cmd) = cmds.recv() => match cmd {
                Cmd::ToggleMute => {
                    let muted = session.toggle_mute().await;
                    status.write().await.muted = muted;
                    // Muting is sending silence; *saying* it is this frame.
                    if let Err(e) = sig.send_mute(muted).await {
                        warn!("mute state not sent to the room: {e:#}");
                    }
                }
                Cmd::React(emoji) => {
                    let data = crate::calls::huddle_data::reaction(&emoji, &me.attendee);
                    match sig.send_data(crate::calls::huddle_data::TOPIC_REACTION, data).await {
                        // The room does not echo it back to us: shown here.
                        Ok(()) => apply_incoming(
                            &mut *status.write().await,
                            crate::calls::huddle_data::Incoming::Reaction {
                                user: me.user.clone(),
                                emoji,
                            },
                        ),
                        Err(e) => warn!("reaction not sent: {e:#}"),
                    }
                }
                Cmd::ToggleHand => {
                    let raised = !status.read().await.raised_hands.contains(&me.user);
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    info!(room = %me.room, user = %me.user, raised, "call: raised hand");
                    let data = crate::calls::huddle_data::hand(&me.room, &me.user, raised, now_ms);
                    match sig.send_data(crate::calls::huddle_data::TOPIC_AWARENESS, data).await {
                        Ok(()) => apply_incoming(
                            &mut *status.write().await,
                            crate::calls::huddle_data::Incoming::Hand {
                                user: me.user.clone(),
                                raised,
                            },
                        ),
                        Err(e) => warn!("raised hand not sent: {e:#}"),
                    }
                }
                Cmd::ToggleScreenShare(display_id) => {
                    #[cfg(feature = "vp8")]
                    if let Some(c) = content.take() {
                        c.stop().await;
                        status.write().await.sharing_own = false;
                    } else {
                        match crate::calls::screen_send::ContentShare::start(
                            signaling_url,
                            join_token,
                            attendee_id,
                            audio_host,
                            display_id,
                        )
                        .await
                        {
                            Ok(c) => {
                                content = Some(c);
                                status.write().await.sharing_own = true;
                            }
                            Err(e) => {
                                warn!("screen sharing not started: {e:#}");
                                status.write().await.sharing_own = false;
                            }
                        }
                    }
                    #[cfg(not(feature = "vp8"))]
                    {
                        let _ = display_id;
                        warn!(
                            "screen sharing not available: build with --features vp8"
                        );
                    }
                }
                Cmd::HangUp => {
                    info!("hang-up: command received");
                    break;
                }
            },
            _ = metrics.tick() => {
                if hangup.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                status.write().await.seconds = started.elapsed().as_secs();
                let sample = crate::calls::signaling::MetricSample {
                    rtt_ms: 25.0,
                    mic_pps: 50.0,
                    mic_bitrate: 16_000.0,
                    spk_pps: 50.0,
                    spk_bitrate: 16_000.0,
                };
                sig.send_client_metrics(
                    crate::calls::signaling::client_metrics(sample),
                )
                .await
                .context("metrics not sent")?;
                if watching.is_some() {
                    if let Some((mid, attendee, group)) = session.screen_info() {
                        let kbps = session.screen_kbps();
                        if last_kbps != Some(kbps) {
                            last_kbps = Some(kbps);
                            if let Err(e) =
                                sig.watch_video(&mid, &attendee, group, kbps).await
                            {
                                warn!("video bitrate not updated: {e:#}");
                            }
                        }
                    }
                }
            }
            _ = level_timer.tick() => {
                let level = session.self_level();
                let mut st = status.write().await;
                if st.self_level != level {
                    st.self_level = level;
                }
                if st.reactions.iter().any(|r| r.at.elapsed() >= REACTION_TTL) {
                    st.reactions.retain(|r| r.at.elapsed() < REACTION_TTL);
                }
            }
            _ = ping_timer.tick() => {
                ping_id += 1;
                sig.send_ping(ping_id).await.context("ping failed")?;
            }
            frame = sig.recv_frame() => {
                let frame = match frame {
                    Ok(f) => f,
                    Err(e) => {
                        info!("signaling interrupted: {e:#}");
                        break;
                    }
                };
                match frame {
                    Some(f) if f.r#type == frame_type::LEAVE => break,
                    Some(f) if f.r#type == frame_type::INDEX => {
                        let found = f.index.as_ref().and_then(crate::calls::signaling::shared_screen);
                        // The index carries every source in the room, so it
                        // says both that a screen has appeared and that it is
                        // gone — the absence is the signal. The stream is what
                        // we compare on, not the person: the same screen can
                        // be announced without a readable user.
                        let stream = found.as_ref().map(|s| s.stream_id);
                        if stream != watching {
                            watching = stream;
                            last_kbps = None;
                            {
                                let mut st = status.write().await;
                                st.screen_on = found.is_some();
                                st.sharing =
                                    found.as_ref().and_then(|s| s.user_id()).map(str::to_string);
                            }
                            if found.is_none() {
                                info!("screen sharing ended");
                                session.stop_screen();
                                let _ = screen_reset.send(None);
                            }
                            if let Some(screen) = found {
                                info!(
                                    "screen sharing: attendee={} external={} stream={}",
                                    screen.attendee, screen.external_user_id, screen.stream_id
                                );
                                if let Err(e) = session
                                    .watch_screen(&mut sig, &screen, audio_host, attendee_id)
                                    .await
                                {
                                    warn!("shared screen not attached: {e:#}");
                                }
                            }
                        }
                    }
                    Some(f)
                        if f.r#type == frame_type::PAUSE
                            || f.r#type == frame_type::RESUME =>
                    {
                        let p = f.pause.as_ref();
                        warn!(
                            "signaling: {} from the server — groups={:?} streams={:?}",
                            if f.r#type == frame_type::PAUSE {
                                "PAUSE"
                            } else {
                                "RESUME"
                            },
                            p.map(|p| p.group_ids.clone()).unwrap_or_default(),
                            p.map(|p| p.stream_ids.clone()).unwrap_or_default(),
                        );
                    }
                    Some(f) if f.data_message.is_some() => {
                        let mut st = status.write().await;
                        for m in f.data_message.iter().flat_map(|d| &d.messages) {
                            let ev = crate::calls::huddle_data::parse(
                                m.topic.as_deref().unwrap_or_default(),
                                m.data.as_deref().unwrap_or_default(),
                                m.sender_external_user_id.as_deref(),
                            );
                            if let Some(ev) = ev {
                                apply_incoming(&mut st, ev);
                            }
                        }
                    }
                    Some(f) if f.audio_stream_id_info.is_some() => {
                        if let Some(info) = &f.audio_stream_id_info {
                            apply_stream_info(&info.streams, &mut stream_users, &mut stream_muted);
                            let now = muted_users(&stream_users, &stream_muted);
                            let mut st = status.write().await;
                            if st.muted_users != now {
                                st.muted_users = now;
                            }
                        }
                    }
                    Some(f) if f.audio_metadata.is_some() => {
                        // The loudest unmuted stream is whoever is talking.
                        let mut best: Option<(u32, String)> = None;
                        if let Some(md) = &f.audio_metadata {
                            for a in &md.attendee_states {
                                if a.muted.unwrap_or(false) {
                                    continue;
                                }
                                let vol = a.volume.unwrap_or(0);
                                if vol < SPEAKER_VOLUME_THRESHOLD {
                                    continue;
                                }
                                let Some(id) = a.audio_stream_id else { continue };
                                if let Some(u) = stream_users.get(&id) {
                                    if best.as_ref().map(|(v, _)| vol > *v).unwrap_or(true) {
                                        best = Some((vol, u.clone()));
                                    }
                                }
                            }
                        }
                        let speaker = best.map(|(_, u)| u);
                        let mut st = status.write().await;
                        if st.speaker != speaker {
                            st.speaker = speaker;
                        }
                    }
                    Some(_) => {}
                    None => break,
                }
            }
        }
    }

    // Hanging up is two things: the `LEAVE` frame on the signaling and
    // closing the media. The room closes when the Chime attendee leaves, not with
    // a REST call.
    #[cfg(feature = "vp8")]
    if let Some(c) = content.take() {
        c.stop().await;
    }
    session.stop_screen();
    let _ = screen_reset.send(None);
    sig.leave().await.ok();
    session.close().await.ok();
    info!("call closed");
    Ok(())
}

#[cfg(test)]
mod mute_tests {
    use super::*;
    use crate::calls::signaling::chime::SdkAudioStreamIdInfo;
    use std::collections::HashMap;

    fn joined(stream: u32, user: &str, muted: bool) -> SdkAudioStreamIdInfo {
        SdkAudioStreamIdInfo {
            audio_stream_id: Some(stream),
            attendee_id: Some(format!("attendee-{stream}")),
            muted: Some(muted),
            external_user_id: Some(format!("T0CPT6RJJUB-R0CQ36C7GCU-{user}")),
            dropped: None,
        }
    }

    /// A mute toggle as the server sends it: the stream and `muted`, no one named.
    fn toggled(stream: u32, muted: bool) -> SdkAudioStreamIdInfo {
        SdkAudioStreamIdInfo {
            audio_stream_id: Some(stream),
            muted: Some(muted),
            ..Default::default()
        }
    }

    #[test]
    fn follows_mute_toggles_that_name_no_one() {
        let (mut users, mut muted) = (HashMap::new(), HashMap::new());
        // Joined: one open, one already muted.
        apply_stream_info(
            &[
                joined(1, "U0CQTQCGJGY", false),
                joined(2, "U0CPJ30N9D5", true),
            ],
            &mut users,
            &mut muted,
        );
        assert_eq!(
            muted_users(&users, &muted),
            ["U0CPJ30N9D5".to_string()].into()
        );
        // Stream 1 mutes, then stream 2 unmutes: the updates carry no user.
        apply_stream_info(&[toggled(1, true)], &mut users, &mut muted);
        apply_stream_info(&[toggled(2, false)], &mut users, &mut muted);
        assert_eq!(
            muted_users(&users, &muted),
            ["U0CQTQCGJGY".to_string()].into()
        );
        // An update without `muted` (seen on leaving) changes nothing.
        apply_stream_info(
            &[SdkAudioStreamIdInfo {
                audio_stream_id: Some(1),
                ..Default::default()
            }],
            &mut users,
            &mut muted,
        );
        assert_eq!(
            muted_users(&users, &muted),
            ["U0CQTQCGJGY".to_string()].into()
        );
    }

    #[test]
    fn a_dropped_stream_is_no_longer_muted() {
        let (mut users, mut muted) = (HashMap::new(), HashMap::new());
        apply_stream_info(&[joined(1, "U0CQTQCGJGY", true)], &mut users, &mut muted);
        let gone = SdkAudioStreamIdInfo {
            audio_stream_id: Some(1),
            dropped: Some(true),
            ..Default::default()
        };
        apply_stream_info(&[gone], &mut users, &mut muted);
        assert!(muted_users(&users, &muted).is_empty());
        assert!(users.is_empty(), "the speaker map forgets it too");
    }
}

#[cfg(test)]
mod huddle_data_tests {
    use super::*;
    use crate::calls::huddle_data::Incoming;

    /// Only Slack refusing the conversation sends a guest to the invite.
    #[test]
    fn only_a_refusal_falls_back_to_the_invite() {
        let err = |s: &str| anyhow::anyhow!("Slack API rooms.join error: {s} (HTTP 200 OK)");
        assert!(is_refusal(&err("permission_denied")));
        assert!(is_refusal(&err("restricted_action")));
        assert!(!is_refusal(&err("ratelimited")));
        assert!(!is_refusal(&err("invalid_auth")));
        assert!(!is_refusal(&err("internal_error")));
        assert!(!is_refusal(&anyhow::anyhow!("error sending request")));
    }

    /// The invite's media stands in for `rooms.join`'s `call`: same keys,
    /// the room as `call_id` (#61). No media, nothing to join with.
    #[test]
    fn an_invite_gives_a_call_shaped_like_rooms_join() {
        let fw =
            serde_json::json!({"meeting": {"MeetingId": "m"}, "attendee": {"AttendeeId": "a"}});
        let inv = Invite {
            room: "R1".into(),
            free_willy: Some(fw.clone()),
        };
        let call = inv.as_call().expect("a call");
        assert_eq!(call["call_id"], "R1");
        assert_eq!(call["free_willy"], fw);
        let bare = Invite {
            room: "R1".into(),
            free_willy: None,
        };
        assert!(bare.as_call().is_none());
    }

    #[test]
    fn our_room_and_user_come_from_the_external_id() {
        assert_eq!(
            room_and_user_from_external_id("T0CPT6RJJUB-R0CQU1B3DB2-U0CQTQCGJGY"),
            Some(("R0CQU1B3DB2".into(), "U0CQTQCGJGY".into()))
        );
        assert_eq!(room_and_user_from_external_id("garbage"), None);
        assert_eq!(room_and_user_from_external_id("T-R-U-extra"), None);
    }

    #[test]
    fn hands_go_up_and_down_and_reactions_pile_up() {
        let mut st = CallStatus::default();
        apply_incoming(
            &mut st,
            Incoming::Hand {
                user: "U1".into(),
                raised: true,
            },
        );
        apply_incoming(
            &mut st,
            Incoming::Hand {
                user: "U2".into(),
                raised: true,
            },
        );
        apply_incoming(
            &mut st,
            Incoming::Hand {
                user: "U1".into(),
                raised: false,
            },
        );
        assert_eq!(st.raised_hands, ["U2".to_string()].into());
        // Lowering a hand that was never up is harmless.
        apply_incoming(
            &mut st,
            Incoming::Hand {
                user: "U3".into(),
                raised: false,
            },
        );
        assert_eq!(st.raised_hands.len(), 1);

        apply_incoming(
            &mut st,
            Incoming::Reaction {
                user: "U1".into(),
                emoji: "+1".into(),
            },
        );
        apply_incoming(
            &mut st,
            Incoming::Reaction {
                user: "U1".into(),
                emoji: "heart".into(),
            },
        );
        let names: Vec<_> = st.reactions.iter().map(|r| r.emoji.as_str()).collect();
        assert_eq!(
            names,
            ["+1", "heart"],
            "in arrival order: the last one is drawn"
        );
    }
}
