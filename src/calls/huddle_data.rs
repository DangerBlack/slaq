//! Reactions and raised hands in a huddle.
//!
//! Neither travels over Slack's WebSocket: both are Chime `DATA_MESSAGE`s on
//! the call's signaling, as protobuf (capture of 2026-12-06, official client
//! against slaq on a test workspace):
//!
//! - **`data-channel`**, a reaction: `{1: {1: <emoji name>, 2: 2}, 4: <attendee>}`.
//!   The name is Slack's (`+1`, `heart`, a workspace custom one), so it is drawn
//!   like a reaction in a message.
//! - **`awareness-sync-channel`**, per-person state, one field per operation:
//!   `11` = set `{1: room, 2: user, 3: {1: "stickyEmoji", 2: "raised_hand",
//!   3: <ms>}}` (a hand up: a "sticky" emoji that stays until cleared), the
//!   same with no `3` = cleared (hand down), `13` = the person's state is gone
//!   (they left).
//!
//! Who sent it comes from the payload's `senderExternalUserId`
//! (`<team>-<room>-<user>`), filled in by the server.

use prost::Message as _;

pub const TOPIC_REACTION: &str = "data-channel";
pub const TOPIC_AWARENESS: &str = "awareness-sync-channel";

/// What a reaction message calls itself in field 2.
const KIND_REACTION: u32 = 2;
const STICKY_EMOJI: &str = "stickyEmoji";
const RAISED_HAND: &str = "raised_hand";

/// The kind sits *inside* the emoji object, next to its name: `0a 06` wraps
/// `0a 02 "+1" 10 02` in the official client's bytes.
#[derive(Clone, PartialEq, prost::Message)]
struct EmojiName {
    #[prost(string, optional, tag = "1")]
    name: Option<String>,
    #[prost(uint32, optional, tag = "2")]
    kind: Option<u32>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct ReactionMsg {
    #[prost(message, optional, tag = "1")]
    emoji: Option<EmojiName>,
    #[prost(string, optional, tag = "4")]
    attendee: Option<String>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct StateEntry {
    #[prost(string, optional, tag = "1")]
    key: Option<String>,
    #[prost(string, optional, tag = "2")]
    value: Option<String>,
    #[prost(uint64, optional, tag = "3")]
    at_ms: Option<u64>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct PersonState {
    #[prost(string, optional, tag = "1")]
    room: Option<String>,
    #[prost(string, optional, tag = "2")]
    user: Option<String>,
    #[prost(message, repeated, tag = "3")]
    entries: Vec<StateEntry>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct AwarenessMsg {
    #[prost(message, optional, tag = "11")]
    set: Option<PersonState>,
    #[prost(message, optional, tag = "13")]
    gone: Option<PersonState>,
}

/// Something a participant did, read off a data message.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// An emoji reaction, by Slack name.
    Reaction { user: String, emoji: String },
    /// The hand went up or down.
    Hand { user: String, raised: bool },
}

/// Reads a data message. `None` for topics and shapes we do not use.
pub fn parse(topic: &str, data: &[u8], sender_external: Option<&str>) -> Option<Incoming> {
    match topic {
        TOPIC_REACTION => {
            let e = ReactionMsg::decode(data).ok()?.emoji?;
            if e.kind.unwrap_or(KIND_REACTION) != KIND_REACTION {
                return None;
            }
            let emoji = e.name.filter(|n| !n.is_empty())?;
            let user =
                crate::calls::signaling::slack_user_from_external_id(sender_external?)?.to_string();
            Some(Incoming::Reaction { user, emoji })
        }
        TOPIC_AWARENESS => {
            let msg = AwarenessMsg::decode(data).ok()?;
            if let Some(set) = msg.set {
                let user = set.user.filter(|u| !u.is_empty())?;
                let raised = set.entries.iter().any(|e| {
                    e.key.as_deref() == Some(STICKY_EMOJI)
                        && e.value.as_deref() == Some(RAISED_HAND)
                });
                return Some(Incoming::Hand { user, raised });
            }
            // Gone from the room: whatever they had up comes down.
            let user = msg.gone?.user.filter(|u| !u.is_empty())?;
            Some(Incoming::Hand {
                user,
                raised: false,
            })
        }
        _ => None,
    }
}

/// The payload of our own reaction.
pub fn reaction(emoji: &str, attendee: &str) -> Vec<u8> {
    ReactionMsg {
        emoji: Some(EmojiName {
            name: Some(emoji.to_string()),
            kind: Some(KIND_REACTION),
        }),
        attendee: Some(attendee.to_string()),
    }
    .encode_to_vec()
}

/// The payload that raises or lowers our hand. Lowering is the same state
/// with no entry, as the official client sends it.
pub fn hand(room: &str, user: &str, raised: bool, now_ms: u64) -> Vec<u8> {
    let entries = if raised {
        vec![StateEntry {
            key: Some(STICKY_EMOJI.to_string()),
            value: Some(RAISED_HAND.to_string()),
            at_ms: Some(now_ms),
        }]
    } else {
        Vec::new()
    };
    AwarenessMsg {
        set: Some(PersonState {
            room: Some(room.to_string()),
            user: Some(user.to_string()),
            entries,
        }),
        gone: None,
    }
    .encode_to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    const SENDER: &str = "T0CPT6RJJUB-R0CQU1B3DB2-U0CQTQCGJGY";

    /// The exact bytes the official client sent (capture of 2026-12-06).
    #[test]
    fn reads_captured_reactions() {
        let thumbs = hex(
            "0a060a022b311002222430393662653734342d633137632d343430302d653632322d343861323238366166643532",
        );
        assert_eq!(
            parse(TOPIC_REACTION, &thumbs, Some(SENDER)),
            Some(Incoming::Reaction {
                user: "U0CQTQCGJGY".into(),
                emoji: "+1".into()
            })
        );
        let heart = hex(
            "0a090a0568656172741002222430393662653734342d633137632d343430302d653632322d343861323238366166643532",
        );
        assert_eq!(
            parse(TOPIC_REACTION, &heart, Some(SENDER)),
            Some(Incoming::Reaction {
                user: "U0CQTQCGJGY".into(),
                emoji: "heart".into()
            })
        );
        // Without a readable sender we cannot say whose it is: dropped.
        assert_eq!(parse(TOPIC_REACTION, &heart, None), None);
    }

    #[test]
    fn reads_captured_hand_up_down_and_leave() {
        let up = hex(
            "5a3d0a0b5230435155314233444232120b55304351545143474a47591a210a0b737469636b79456d6f6a69120b7261697365645f68616e6418effa85e8a434",
        );
        assert_eq!(
            parse(TOPIC_AWARENESS, &up, Some(SENDER)),
            Some(Incoming::Hand {
                user: "U0CQTQCGJGY".into(),
                raised: true
            })
        );
        let down = hex("5a1a0a0b5230435155314233444232120b55304351545143474a4759");
        assert_eq!(
            parse(TOPIC_AWARENESS, &down, Some(SENDER)),
            Some(Incoming::Hand {
                user: "U0CQTQCGJGY".into(),
                raised: false
            })
        );
        let gone = hex("6a1a0a0b5230435155314233444232120b55304351545143474a4759");
        assert_eq!(
            parse(TOPIC_AWARENESS, &gone, Some(SENDER)),
            Some(Incoming::Hand {
                user: "U0CQTQCGJGY".into(),
                raised: false
            })
        );
    }

    /// What we send is byte-for-byte what the official client sends, apart
    /// from the attendee and the time.
    #[test]
    fn our_payloads_match_the_official_client() {
        assert_eq!(
            reaction("+1", "096be744-c17c-4400-e622-48a2286afd52"),
            hex(
                "0a060a022b311002222430393662653734342d633137632d343430302d653632322d343861323238366166643532"
            )
        );
        assert_eq!(
            hand("R0CQU1B3DB2", "U0CQTQCGJGY", true, 1_796_588_273_007),
            hex(
                "5a3d0a0b5230435155314233444232120b55304351545143474a47591a210a0b737469636b79456d6f6a69120b7261697365645f68616e6418effa85e8a434"
            )
        );
        assert_eq!(
            hand("R0CQU1B3DB2", "U0CQTQCGJGY", false, 0),
            hex("5a1a0a0b5230435155314233444232120b55304351545143474a4759")
        );
    }

    #[test]
    fn ignores_other_topics_and_garbage() {
        assert_eq!(parse("something-else", b"\x0a\x00", Some(SENDER)), None);
        assert_eq!(parse(TOPIC_REACTION, b"\xff\xff\xff", Some(SENDER)), None);
    }
}
