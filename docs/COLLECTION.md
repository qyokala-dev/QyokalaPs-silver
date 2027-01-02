# World collectibles: containers, scattered children, and unlock conditions

> Subsystem behavior/provenance note. Current implementation and commands are Rust; see [RUNNING.md](RUNNING.md) and [RUST-PARITY.md](RUST-PARITY.md). Historical source identifiers and assertion totals below describe the predecessor and are not new Rust gameplay evidence.

This note covers `CS_COLLECTION_GET_LIST`, `CS_COLLECTION_OPERATE` and
`CS_LOCK_PICKING_ACTION_REQ`. The behavior is derived from the authored client
tables of the matched client build; it is not captured official server code, so
in-game verification is still required.

## Authored sources

| Table | Rows used | Meaning |
| --- | --- | --- |
| `p_worldcollectobjtable` | 3,531 placements | Where a collectible stands: block, position, heading and template |
| `p_collectiontable` | 431 templates | Reward (`DropID`), scatter geometry (`angle`, `radius`), container group (`CollectionDropID`), `AutoDestroy` |
| `p_collectiondroptable` | 16 rows | Container group to child template mapping (`GroupID`, `Weight`, `CollectionID`) |
| `c_worldcollectclientdata` | 3,531 client states | `InitialState` 1002 marks an object the server keeps locked |
| `p_lockinstancetable` | 39 lock tiers | Lock identities addressed by the client lock-picking mini-game |

The content lives in `server/content/collection.json` with its hashes in
`server/content/collection_manifest.json`; `Content::load` verifies both.

## Static collectibles

A placement is collected by its `uniq_id`. `CS_COLLECTION_OPERATE` with
`op=1` grants the template's `DropID` entries through `p_droptable_system`
fixed drops, marks the placement consumed (`3` when `AutoDestroy`, otherwise
`2`) and records the state in `qy_collection`. The grant, the state change and
the effect receipt share one transaction, so a retry cannot award twice.

`op=2` destroys a placement without a reward.

## Containers and their scattered children

Nine templates carry a `CollectionDropID` instead of a `DropID`; the container
itself holds no reward. Opening one rolls `p_collectiondroptable`: every
`GroupID` of that `CollectionDropID` is an independent scatter slot, and the
rows inside a group are rolled by their relative `Weight`. Each selected child
template is spawned as a server-owned dynamic collectible:

- identity at or above 1,000,000,000, allocated per role from the persisted
  maximum, because the client treats every identity at or above that bound as
  a dynamic object and resolves its configuration through `from_id`;
- placement on the container's circle: `radius` world units at the container's
  heading, stepping by the authored `angle` per slot;
- persisted in `qy_collection_dynamic` with the parent's position as its
  origin, `from_type` 2 (produced by a collectible) and `from_id` set to the
  container identity;
- announced with `SC_COLLECTION_DATA_NTF` and restored by the next
  `CS_COLLECTION_GET_LIST`, so a reconnect keeps the scattered children.

A child that carries its own `DropID` grants that reward when it is collected.
A child without one stays collectable and reports that the reward is
unavailable instead of being consumed for nothing. The container is consumed
once; a second `op=1` on it is an idempotent success without a second scatter.

## Unlock conditions

`c_collectsystemconst.ServerLockStateID` is 1002. A placement with
`InitialState` 1002 reports `ECS_LOCK` until its authored
`CollectUnlockType` is satisfied:

| `CollectUnlockType` | Trigger | Server source |
| --- | --- | --- |
| 1 `BattleWin` | The referenced encounter is cleared | `SC_LEAVE_BATTLE` with a success result |
| 2 `TaskStepFinish` | The referenced quest step finishes | quest step completion |
| 3 `LockPicking` | The referenced lock instance is solved | `CS_LOCK_PICKING_ACTION_REQ` with `is_success` |

A release persists the placement as available (`qy_collection` status 1) and
pushes `SC_COLLECTION_DATA_NTF` with the new state. Unknown lock instances are
rejected with the invalid-result code, so no unlock is invented for a lock the
client never opened.

## Limits

- The scatter is bounded to 16 children per container.
- Dynamic identities stop at 4,294,967,295.
- Templates with neither a `DropID` nor a drop group remain collectable and
  report `ENM_TEXT_CMD_FORBIDDEN_BY_SERVER`; they are never consumed silently.
- Battle- and task-spawned collectibles (`EnmCollectionFromType` 3 and 4) are
  not modelled; only container children are spawned so far.

## Validation

`cargo test -p qyokala-server --lib` covers the container scatter and its
reward, the scattered child surviving the list sync, and the lock-picking
release of a locked collectible. These are backend checks; opening a container
in the client still has to be confirmed by the player.
