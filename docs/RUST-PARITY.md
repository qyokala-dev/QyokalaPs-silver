# Rust parity and remaining evidence

The target is the existing backend's recovered behavior, including its
unavailable branches. A native response name, empty read contract, successful
codec roundtrip or passing backend test is not proof of an implemented official
mechanic or a playable campaign.

## Implemented in Rust

| Area | Implementation |
| --- | --- |
| HTTP/accounts | Direct Hyper HTTP/1.1, bootstrap, announcements, account/profile API, one-action browser UI, isolated authenticated gacha history |
| Native transport | X25519/BLAKE2b/AES-GCM, TCP ordering, heartbeat clock, authenticated UDP, replay protection, resumable generations, cleanup |
| Economy | Transactional stack/currency aliases, fixed drops, consumables, recipes/crafting, rewards/receipts, equipment/Motive instances, cosmetics, furniture and creature ownership |
| Gacha | Configurable local probabilities/costs/pity, schedule/limits, duplicate conversion, durable overflow, rebates, self-selection, persistent draw history |
| Character/Motive progression | Character levels/breakthrough, Motive Amplify/refinement/breakthrough/decomposition, slot swaps/locks/skins, talent/constellation and combined attributes; worn equipment refine levels (`P_MainEquipmentRefineTable` curves) and main-equipment enchant slots (`P_MainEquipmentEnchantTable`/`P_MainEquipmentEnchantLvTable`) are folded into the attribute pipeline (`equipment_modifiers` content domain) |
| Combat | Native encounter identity/UID/seed, encrypted attribute groups, verified temporary story profiles, result validation and cleanup |
| Repeatable Dungeons | `CS_DUNGEONS_FULL_DATA`/`ENTER`/`FINISH`/`ENTER_ALREADY`/`CURRENT_DATA`/`REPLAY`/`SELECT_REWARD_REQ`/`SWEEP_REQ`/`GROUP_UNLOCK_REQ` backed by the authored dungeon, type and group tables and `S_DropTable` reward rows: per-dungeon victory counts, day/week completion limits, vitality cost, continuous runs, first-pass drops, sweep and durable group state (`dungeons` domain, `qy_dungeon_*`) |
| Abyss settlement | `CS_REQ_ABYSS_INFO`/`ENTER`/`PROGRESS_UPDATE`/`FINISH`/`ENTER_ALREADY`/`STAR_AWARD` backed by `abyss` content: sequential layer unlock, per-room finish times, authored target-task time thresholds for layer stars, persistent clears, star totals and one-shot star-tier reward claims (`qy_abyss_*`) |
| Wanted Poster / Hilbert's Hotel | `CS_ENTER_WANTED` validates the authored entry/poster, records the entry and map session (`qy_wanted_entry`/`qy_wanted_state`/`qy_wanted_run`), admits the poster map while the session is active, and runs an authored route step machine: route steps from `P_WantedPosterProcessTable`, event/NPC schedules from `P_WantedPosterEventTable`/`P_WantedPosterNPCTable`, NPC interaction (`CS_WANTED_NPC_INTERACT_REQ`), step-clear awards from `P_WantedPosterStepCountTable`, door transition to the next step, walk-away/victory settlement (`CS_WANTED_OVER`) with first-clear `FirstAward`/repeat `OptionalAward` drops, talent point display and weekly credit. Outside meta: talent tree (`CS_WANTED_TALENT_REQ`/`ACTIVE_REQ`/`RESET_REQ` with prerequisite and `NodeConsume` checks), weekly credit data/claims (`CS_WANTED_CREDIT_DATA`/`CLAIM`/`CLAIM_ALL`, capped by `P_WPCreditTable`), player switches (`P_WPSwitch`), choose-drop presets, gem warehouse query/auto-equip switch. Inside queries: bless/bond, bionics, relics, effects, adventures (persisted), shops (`P_WantedPosterShop`/`P_WPShop` read and coin purchase), revive cost table, recover, reset point and leave. Step awards, bless/bionic/relic effect rolls, in-run coin sources and gem evolve/merge recipes come from server-only tables absent from client data and stay limited |
| Quest lifecycle | Accept/activate/reset, reports, monotonic progress, local variables, tracking, bounded pump, rewards, successors and interrupted-encounter checkpoint recovery |
| Quest actions | All 34 configured operations in quest_action_rules.json, plus client reports and admitted map-arrival types 4/46 |
| Travel | Map admission/physical level checks, savepoint/teleport permissions, staged spawn, persisted intents, immutable parallel-world entry/return and stale-position rejection |
| Menus | City Events, sign-in/task activities, Agenda/Abyss read preview, static currency Store/NPC shops, Phase Plan, achievements, Detective Talents, in-app social follow channels and their reward tiers (`follow` content domain, `qy_follow_channel`/`qy_follow_reward`) |
| Cases/letters | Native clue/evidence ownership, deductions/board stages, publication/backtracking/rewards/video validation; quest-triggered letters/read/reply/costs/reward claims |
| World collectibles | Static collectible placement (`p_worldcollectobjtable`), per-object collect/destroy via `CS_COLLECTION_GET_LIST` / `CS_COLLECTION_OPERATE`, fixed-drop rewards resolved through `p_droptable_system`, idempotent `qy_collection` state; still-locked objects report ECS_LOCK. Containers (`CollectionDropID`) scatter their authored children: `p_collectiondroptable` groups are rolled by `Weight`, one child template per `GroupID`, and each child is spawned as a server-owned dynamic collectible (identity at or above 1,000,000,000, `qy_collection_dynamic`) announced through `SC_COLLECTION_DATA_NTF` and restored by the list sync. Locked objects unlock through their authored `CollectUnlockType` (`BattleWin` on a cleared encounter, `TaskStepFinish` on a finished quest step, `LockPicking` on `CS_LOCK_PICKING_ACTION_REQ`) and the release is persisted and notified. Templates with neither a `DropID` nor a drop group stay collectable and report FORBIDDEN rather than being consumed for zero reward. Battle- and task-spawned collectibles are still not modelled |
| Functional NPC positions | `CS_NPC_POS_REQ` (up to 2000 MapIDs) and `CS_NPC_POS_BY_ID_REQ` (up to 200 IDs) serve the composite `P_FunctionalNPCTable` (`p_functionalnpctable_main` 338 rows, `p_functionalnpctable_qd` 6 rows, `p_functionalnpc_com` 987 rows, `p_functionalnpc_com_qd` 22 rows) as scale-100 `Vector3Int` (`npc` content domain). Main/QD rows carry authored positions; Com rows have no coordinates client-side, so quest-targeted NormalConversationNPCs (`17010100`, `281304001`, `8002`, `8004`) get local positions: `17010100` uses the authored behind-counter task NPC spot `(139826.13, 32873.84)` on the cafe floor `z=32143.16`, the others use their authored `NavNPCID` nav points. Rows without coordinates are not served. Replaces the empty `contracts` stub and `FORBIDDEN` rejection |
| Affinity memoir & events | Persisted per-role `qy_affinity_memoir` records served by `CS_REQ_AFFINITY_MEMOIR_EVENT_LIST`, marked read via `CS_REQ_AFFINITY_READ_MEMOIR_EVENT` (returns full per-character `read_ids` and syncs `red_point_info.read_memoir_events`), favorited via `CS_REQ_AFFINITY_MEMOIR_FAVORITE`, and pushed via `SC_AFFINITY_MEMOIR_EVENT_ADD_NTF`. Records come from `IsRecord` `p_affinityevent` rules (15, 17, 20-27 excluding types absent from `c_affinityevent`), `SetAsAssistant` (15), and gift `AffinityStageUp` (21); validated against `c_affinityevent` `Titles`/`Contents` and `RecordArgs` with one card per `(char_uid, event_type, param)` local idempotency policy. `CS_REQ_AFFINITY_EVENT` applies `p_affinityevent` `LimitType`/`LimitValue`/`IntArgs` limits and `DailyMaxEventAffinityValue` cap (`qy_affinity_event_limit`, `qy_affinity_event_day`). `CS_REQ_AFFINITY_ASSISTANT` sets/cancels `c_affinityassistantpos` slots and displaces occupants; `CS_REQ_AFFINITY_READ_MEMOIR_PHOTO` marks unlocked photos read; `CS_REQ_AFFINITY_SET_COVER_PHOTO` sets/clears unlocked covers; Souvenir (25) unlocks its `c_affinitymemoir` photo. All three tables are also created by additive v12 profile migration |
| Other state | Affinity/gifts/quotas, world time/weather, saved/temporary teams, vehicles, graphic/rookie guides, collectibles/profile settings, region/exposure queries; lock picking profile (`CS_LOCK_PICKING_DATA_REQ`/`ACTION_REQ` with authored pin table, timer recovery and persisted durability/pin consumption) |
| Social/admin | Per-account bot/history/read states, max/grant/unlock/debug quest commands, explicit local practice signal |
| Compatibility reads | Existing starter read/pair contracts, language and friend settings; an empty contract is not a completed mechanic |

At the migration checkpoint, all 157 predecessor literal request names that occur outside the diagnostic-only
`CS_PROGRESS_EVENT_TRIGGER` marker now have corresponding Rust paths.
This is a static source inventory, not an assertion of equal behavior for
every input. Additional template contracts are loaded from `server/contracts.json`.
The validation document identifies independent fixtures and selected behavior
checks that were actually executed.

## Unavailable or not established

- All configured required quest action types now have local rules. Type 28
  waits for the persisted dungeon victory count (`qy_dungeon_finish`) to reach
  its authored parameter, type 33 waits for an entered Wanted Poster entry
  whose poster uses WantedMode 2 (`qy_wanted_entry`), and type 43 waits for a
  cleared Abyss layer (`qy_abyss_clear`). These are derived local mappings with
  `runtime_verified: false`. Types 9, 10 and 23 have validated local rules
  (`grant_case_evidence`, `wait_case_evidence_decrypted`, `wait_world_context`):
  the world-context rule compares the current world through the c_worlddata
  `BelongWorldID` grouping the client uses, and the 207 authored type-23
  `fail_action` conditions now roll their step back to the authored
  `rollback_step_when_fail` instead of never executing. The 33 type-23 rows
  whose second parameter selects an unrecovered mode stay unevaluated. Run
  `--audit-content` for the current list and counts, or
  read [the captured report](RUST-CONTENT-AUDIT.json). Types 27, 51, 52 and 54
  now have validated local rules (`wait_book_read`, `wait_guide_complete`,
  `wait_shop_purchase`, `activate_quest`); type 52 is backed by the buff-shop
  catalog (p_shopbufftable rows for groups 1/4) and qy_shop_purchase, grounding
  `wait_shop_purchase` in the shop-202 ordering UI; `runtime_verified` stays
  false. Buff-shop food purchases apply their authored outside buffs when the
  item is granted, because the client shows no use button for those items.
- Items with `UseType` `AddBuffEffect` now apply their authored outside buffs:
  the effect row of `p_itemeffecttable` lists the buff ids of
  `p_outsidebufftable`, and the server records them in `qy_buff` with the
  authored battle count, replacing the buffs of the same mutex group and
  refreshing a repeated buff. The client learns about them through
  `SC_BUFF_ADD`, `SC_BUFF_DEL`, `SC_BUFF_UPDATE` and the login-time
  `SC_BUFF_SYNC`. Buff items whose `Param` has no authored effect row stay
  rejected. The buff values themselves stay client side: the server does not
  settle the healing or the attribute bonus of a buff, it only keeps the buff
  state and the protocol in sync.
- A step that declares failure conditions is failed by the client report of one
  of those conditions or by the authored world-context condition, and returns to
  its rollback step with the rolled-back range losing its recorded progress.
  The 13 authored failure conditions without a rollback step stay pending
  instead of inventing a destination.
- Affinity subsystems `CS_REQ_AFFINITY_COUPLE_ACTION`,
  `CS_REQ_AFFINITY_ACCEPT_DATE_TASK` and `CS_REQ_AFFINITY_INVITE_START` are
  implemented from the authored affinity tables: a couple action records its
  completion, unlocks its memoir photo and runs the type-17 event, an
  appointment starts its date task and grants the appointment reward once
  through its receipt, and an invite spends one of the two daily invites of
  the role. `CS_REQ_AFFINITY_ROLLBACK_TASK` returns the in-flight date tasks
  to their first step with a local rate limit. The daily invite reset follows
  the same local 00:00 UTC policy as the gift allowance, and the return-gift
  threshold still blocks gifts before the threshold is reached.
  Memoir recording covers
  `IsRecord` `p_affinityevent` types with `c_affinityevent` config (15, 17, 20-27),
  deduplicated per `(char_uid, event_type, param)` as a documented local
  idempotency policy. The gameplay subsystems report their own events: a
  collected object reports `Collect`/`OpenChest` and a cleared world battle
  reports `WorldBattle`. The `PoiTaskFinished` and `LetterReceived` events
  stay unwired because their per-character target is not recoverable from the
  current tables.
- Story temporary teams remain limited to the two prologue sources
  (100010135/team 13 and 100010146/team 12). Other authored world sources such
  as 1100216/team 16 (task 11002 steps 11002024-11002025, protagonist + 劳伦)
  are rejected with the explicit temporary-team error until their training and
  attribute profiles are generated.
- Skip profiles seed the skipped checkpoint task rewards (600000, 600001) and
  the story character granted by task 11001 step 11001001 (劳伦, item
  11041006), so a Skip save starts at team level 6 instead of level 1 with no
  companion. Existing v12 Skip profiles whose checkpoint receipts still carry
  the legacy `'Local skip checkpoint; no quest reward imported or granted'`
  marker (or lack those receipts) are backfilled once inside the additive
  migration transaction and have their receipt detail updated, so later logins
  never double-grant.
  Several rules are derived local mappings, explicitly marked
  `runtime_verified: false` in the source metadata.
- Legacy case/evidence references absent from this build, unrecovered condition
  modes and missing graph stages cannot be reconstructed by renaming a handler.
- Combat registration/attribute exchange does not recover authoritative damage,
  loot tables or official encounter settlement. No invented successful reward
  or forced quest completion is added.
- Abyss entry, room progress, layer settlement, stars and star-tier rewards are
  implemented from authored tables and the client-reported `CS_REQ_ABYSS_FINISH`
  outcome. The server does not independently verify battle damage or victory;
  it records the reported room times and computes stars from the authored
  target-task `CostTime` thresholds. Wanted Poster / Hilbert's Hotel records the
  entry, admits the hotel map and runs a local route step state machine using
  authored process/event/NPC/step-award tables and the persisted play id
  (`runtime_verified: false`): the official per-step event roll, three-choice
  step award generation, bless/bionic/relic effect rolls, in-run coin sources,
  bionic give-up and stamina exchange, and gem evolve/merge recipes
  (`GemSource` is absent from the dumped client `P_WPGem`) remain unavailable.
  `AddWantedCredit` (18), `WantedTalentPoint` (17) and `AddBPExp` (11, wanted
  season score) automatic items are consumed into persisted wanted progress;
  monthly-card/big-month-card period state and fiat purchases remain stubs. Dungeon rewards use `P_DropTable_System` fixed rows first and
  fall back to the authored `S_DropTable` rows when only preview rows exist;
  the 36 dungeons without authored reward rows log `DUNGEON_REWARD_UNAVAILABLE`
  and grant nothing. Housing placement, patrol spawn rules/coordinates absent
  from metadata, fiat purchases, timed stock and unknown item effects stay gated.
  Exposure monster-list replies omit `NPCGroupIDList` entries that have no
  authored `p_npcgroupenterbattle` rule so subregion caches succeed, and patrol
  cooldown queries return `result = 0` with an empty `cd_monsters` list instead
  of code 100.
- Existing empty starter contracts (for example monthly-card/lock-picking state)
  retain their limited scope. The in-app social follow rewards are implemented
  from the authored channel and tier tables: a reported channel is recorded
  once, a tier is claimable when the player follows at least that many
  official channels, and the tier reward is granted once through its receipt.
- The native login extension is source/Lua tested, not deployed in-game.
  Native WebView authentication handoff and both tutorial choices need client tests.
- Existing single-profile saves need an explicit backed-up import workflow.
  The primary server launcher now uses Rust. Historical tests did not switch existing sessions.
- Other client builds and equivalent-workload performance gains are unverified.

The Rust binary does not depend on the C# runtime. The predecessor source is retained only in [Git history](https://github.com/qyokala-dev/QyokalaPs-silver/tree/f20ab4f) as a reference while unresolved semantics and client integration are verified.
`gameplay_ready: false` stays in place until actual client evidence supports
changing it. No official game files are modified by the backend migration.

## Main-menu scope

| Screenshot tile | Rust scope |
| --- | --- |
| City Events | Local availability, sign-in and supported task-activity rewards |
| Agenda | Abyss info/entry/progress/finish/star awards and repeatable dungeon full data/entry/finish/sweep; Wanted Poster (Hilbert's Hotel) entry, route step/NPC loop, settlement and outside talent/credit/switch/gem-warehouse systems are implemented, while authored three-choice step awards and in-run resource effects stay limited |
| Characters | Ownership, growth, equipment, Motives, costumes, talent and constellation state |
| Partners | Saved/active team membership, names and team selection |
| City Affairs | Existing empty intel-center initialization; no invented income/progression |
| Inventory | Native stacks/currencies/instances, supported use/drop/crafting and locks |
| Commissions | Quest lifecycle/actions/tracking, with explicit unresolved types |
| Phase Plan | Authored targets/stages, local stage policy, durable progress and claims |
| Store | Authored static game-currency purchases and native tab/list responses |
| Revelation | Local configurable draws, pity/costs/duplicates/rebates/selection/history |
| Map | Admitted travel, teleport/savepoints, region ownership, parallel return and exposure queries |
| Acquaintances | Owned-character affinity, supported gifts/quotas and read/reward state |
| Detective Talents | Native tree/node data, prerequisites and transactional upgrades |
| Property | Existing empty house initialization and furniture inventory; placement/income unavailable |
| Argent Port | Existing native shop-302 routing and supported static exchanges |
| Evidence Board | Authored cases/clues/evidence, deductions, stages and supported claims |
| Sparrow Mail | Authored quest-letter delivery, read/reply, item costs and reward claims |

These are backend scopes, not claims that all menu animations or client-side
mechanics have been verified. Native menu mappings come from the existing
[build-specific audit](MENU-AUDIT.md); Rust behavior evidence is listed in
[validation](RUST-VALIDATION.md).
