# Owned values in interpreted Actors

`handlers.cer` defines the interpreter-only `Library` Actor. Its state,
messages and replies contain String, Binary, Vec, Map, a user struct and
a user enum. It includes collection updates, nested stable places, while,
for and a list comprehension.

| Handler ID | Handler | Arguments | Reply |
|---|---|---|---|
| 1 | Add | title:String, bytes:Binary | u64 |
| 2 | Snapshot | none | Vec<Document> |
| 3 | Titles | none | Vec<String> |
| 4 | Remove | title:String | Option<Document> |
| 5 | Reset | none | Binary |
| 6 | TagAll | suffix:String | u64 |
| 7 | Last | none | Selection |

Embed with `ActorPlan::compile_vm`, which uses
`ucellc_actor::owned_actor::lower_actor_vm_plan`. The old `ActorPlan::compile`
and native Guest/stackless publishing entry points retain their own profile.
The VM plan must not be passed to a native frame or descriptor API.

Each handler works on a private logical-value snapshot. Reading `state.field`
produces an independent value snapshot; assignments and collection mutators
write back to that state place. A successful return captures the reply and
all state fields in stable field-ID order. Arithmetic faults or traps do not
produce a successful captured commit. State and messages use typed logical
encoding rather than serializing native heap pointers.

The current synchronous profile accepts pure collection/string intrinsics,
declared enum constructors and concrete synchronous helpers with resumable
call frames. Print, borrowed references and async Handlers remain outside
this entry; a separate explicit async Actor driver is documented in
docs/可暂停调用与异步Actor.md. Constructors with arguments and
source upgrade blocks remain outside this initial profile.

Source development only: this example has not been run, and no native image
or service was started during this batch.
