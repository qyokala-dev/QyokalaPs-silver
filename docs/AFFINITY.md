# Acquaintances and quest gifting

> Subsystem behavior/provenance note. Current implementation and commands are Rust; see [RUNNING.md](RUNNING.md) and [RUST-PARITY.md](RUST-PARITY.md). Historical source identifiers and assertion totals below describe the predecessor and are not new Rust gameplay evidence.

The Rust backend implements native affinity initialization, ordinary gifts,
fixed level-reward claims and unlocked stage/intel/voice read state. Metadata
contains **19 acquaintance characters, 27 gifts and 190 level rows** from the
latest mounted table layers. Only owned character instances appear in the
native list. Protagonists and unknown/other-role instances cannot be used as
gift recipients.

This is a partial affinity implementation, not complete official relationship
progression. Backend tests do not prove that the corresponding game UI works.

## Native commands

| Request | Behavior |
| --- | --- |
| `CS_REQ_AFFINITY_INFO` | Real owned instances, saved level/experience, gift counters, ordinary allowances and character-specific task quotas. |
| `CS_REQ_AFFINITY_GIFT` | Validate all authored gift restrictions and quantities, consume items, apply base/preference values and advance through the defined experience thresholds atomically. |
| `CS_REQ_AFFINITY_REWARD` | Grant all unclaimed authored level rewards through the real economy and save the highest claimed level in the same transaction. |
| `CS_REQ_AFFINITY_READ_STAGE` | Mark an unlocked stage read monotonically. |
| `CS_REQ_AFFINITY_READ_INTEL` | Validate the entire requested batch against unlocked intel identities before saving its deduplicated set. |
| `CS_REQ_AFFINITY_READ_VOICE` | Apply the equivalent unlocked-voice validation and persistence. |

The native instance identity is `char_uid`. Item entries use `item_id`/`count`.
No command IDs are guessed: the existing verified descriptor/command catalog
encodes and decodes the actual build's messages.

## Quest types 42 and 53

The authored tutorial `41012`, step `41012003`, pairs character `1004` with a
one-item allowance. Native `TaskGiftQuotaEntry` explicitly permits this quota
to exist before the character is owned, independently of ordinary daily
limits. Current client code includes that allowance in its pre-gift checks.

The derived local mappings are:

- **53:** prepare the authored quota once when the exact active step enters
  its matching world. Preparation writes its receipt and sends
  `SC_AFFINITY_INFO_UPDATE_NTF`, but does **not** complete the attached guide.
- **42:** wait for an actual native gift that consumed an allowance from that
  quest. Owning the character, an earlier unrelated gift or a client progress
  claim cannot satisfy this condition.

After gifting, the guide must still acknowledge completion before the quest
advances to `41012004`. Replaying the checkpoint cannot create another quota.
Both mappings remain `runtime_verified: false`; the original server enum
names and a matching official execution trace remain unavailable.

## Ordinary limits and explicit local policies

The recovered `AffinityCommConfType` symbols resolve authored limits of
**three ordinary gift items per character** and **twelve shared gift items**.
Limits count the submitted item quantities, not the number of requests.
The local reset is **00:00 UTC**. Clock rollback does not replenish a newer
stored day. This reset schedule is private-server policy, not an official
schedule claim.

Dedicated quest allowance is consumed before ordinary allowance as an explicit
local priority policy. Invite gifts are accepted while the role still has an
invite of the current day; they do not consume the quest allowance. The info
snapshot reports the remaining daily invites of the role. No extra ordinary
gift allowance or efficiency bonus is invented.

Each new valid gift request is a separate operation. The transport protects
packet replay; identical requests are not deduplicated forever, because the
player may intentionally give the same item again. Fixed reward claims have
their own persisted claimed-level protection.

## Couple actions, appointments, invites and rollback

Four interaction protocols are implemented from the authored affinity tables
(`p_affinityinteractionreward`, `c_affinityanimation`, `c_affinityinvitelocation`,
`p_affinitycharactertask`):

- `CS_REQ_AFFINITY_COUPLE_ACTION` accepts a couple action of the owned
  character, records it in `red_point_info.completed_couple_action_ids`,
  unlocks the authored memoir photo of that action and runs the couple-action
  affinity event (type 17, ten affinity once per day, with its memoir card).
  A locked action, an unknown action and a character the player does not own
  are refused.
- `CS_REQ_AFFINITY_ACCEPT_DATE_TASK` accepts an authored appointment whose
  affinity level, unlock task and unfinished date task match, and starts that
  date task. The completion of a date task records
  `completed_date_task_ids`, writes the type-24 memoir event with the task
  identity, unlocks the appointment photo and grants the appointment reward
  once through its own receipt.
- `CS_REQ_AFFINITY_INVITE_START` spends one of the two daily invites of the
  role, counts the invite of that character and place and remembers the played
  scenario. An unknown place, a locked place, a foreign scenario and an
  exhausted daily count are refused with the native affinity codes.
- `CS_REQ_AFFINITY_ROLLBACK_TASK` returns the in-flight affinity date tasks to
  their first step and clears their recorded progress, as the client does when
  a romantic date starts. The request is rate limited per role; the window is
  a local policy.

The daily invite reset follows the same local **00:00 UTC** policy as the
gift allowance. All four mappings stay `runtime_verified: false`.

## Gameplay events

Gameplay subsystems report their own affinity event, because the client only
sends `CS_REQ_AFFINITY_EVENT` from its dialogue interface:

- a collected world object reports `Collect` (3), or `OpenChest` (4) when the
  template is a chest (`EnmCollectionType.CHEST` is collection type 1 in the
  client tables);
- a cleared world battle reports `WorldBattle` (2).

`PoiTaskFinished` (1) and `LetterReceived` (27) stay unwired: the per
character target of those events is not recoverable from the current tables,
and a team event would count them for characters that never took part in the
quest or letter.

## Remaining gates

The authored return-gift threshold is **2,000 affinity value**, with a return
drop reference. The exact award trigger and reset semantics are not recovered.
As a conservative boundary, a request reaching that threshold in accumulated
gift value is rejected **before any item, experience or quota is consumed**.
This boundary is a local guard, not a claim about official return-gift behavior.
No replacement drop distribution is invented.

Assistants, activity-event affinity, stage-break behavior and efficiency
bonuses remain incomplete. Their presence in client metadata does not make
them implemented gameplay.

## Storage and diagnostics

Schema **11** adds `qy_affinity`, `qy_affinity_day` and
`qy_affinity_task_gift`. Native progress and red-point fields are protobuf
BLOBs. Stored quota rows must match the exact authored action, task, recipient
and original count; modified rows cannot manufacture free gifts.

`AFFINITY_GIFT_COMMITTED` records recipient, item count, gained value and
ordinary/quest quota usage. `AFFINITY_OPERATION_REJECTED` includes the native
result and reason. Existing quest diagnostics retain exact action context.
Stop the backend and back up the entire account/profile state directory before upgrading; see [DATABASE.md](DATABASE.md).

## Verification

The full Release suite passed **2,098 assertions with the private saved-city
fixture**. Tests cover authored preference values, level remainders, real item
consumption, exhausted/shared limits, UTC rollover/clock rollback, ownership
isolation, locked read identities, reward capacity rollback, reopening,
corrupt quotas and the gift/guide ordering of quest `41012`.

The recording session continued on the previous stable schema-10 package.
This development change does not hot-reload its running server or DLL.
