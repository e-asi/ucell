# ucell `.cer` language specification — v0.1 working profile

**Status:** proposed language baseline + source-implemented subset. NOT a frozen
language standard. Branch `feature/runtime-s0`. No compilation, source tests,
CI or target validation has been run. Parent design authority:
`ucell_新编程语言_技术设计与开发计划书_v2.2.md` §4–5, §6.8, §22.
A grammar rule in this document is not a claim that full code generation,
effect safety, schema compatibility or hot-upgrade acceptance has passed.

## 1. Design constraints

- UTF-8 source in `.cer`, `ucellc` compiler, immutable code-release
  publication inside a signed `.arb` bundle.
- Strong static typing; explicitly typed public ABI, local inference.
  `i64/u64/bool` form the native scalar compiler bootstrap profile.
- Default no implicit null, use `Option<T>`; `Result<T,E>` and `?`
  are **target-language** error-handling constructs, not yet supported
  end-to-end by current parser/codegen.
- Actor owns private mutable state; one active state handler per Actor.
  Async Actor suspension is NOT implicit concurrent state reentrancy.
- All Wire/State schemas use explicit stable numeric field/message
  identities; source member names are not transport identities.
- Hot update executes at an Actor quiescent boundary and retains old
  CodeImage while native continuations/callbacks still reference it.
- Local `send` means bounded queue admission, NOT completion; `call`
  must use correlated completion, cancellation requests and a timeout.
- All external Effects can be uncertain after crash; no implicit
  exactly-once or automatic replay of irreversible native calls.

## 2. Lexical and module syntax (implemented source subset)

Identifiers are Unicode alphabetic or underscore followed by
Unicode alphanumeric or underscore (exact normalization policy remains
unfrozen). UTF-8 is required; byte spans are retained in diagnostics.
Supports nested `/* ... */`, line `// ...`, decimal and `0x` integers
within currently parsed signed i64, double-quoted strings with
`\\n`, `\\r`, `\\t`, `\\0`, `\\\"`, `\\\\`.

```cer
module game.world.player;

pub fn square(n: i64) -> i64 {
    return n * n;
}
```

`module` is optional in the bootstrap parser. Dotted paths are
parsed as a single AST `String`; package imports and linking remain
open. The source lexer accepts a larger operator vocabulary than the
current compiler can lower; lexing an operator does not make it legal
in every context.

### Core subset EBNF (informative, as implemented)

```ebnf
program        = ["module", ident, {"." , ident}, ";"], { item } ;
item           = {"@" attribute}, ["pub"], ["async"], "fn", fn_decl
               | {"@" attribute}, ["pub"], "actor", actor_decl ;
fn_decl        = ident, "(", [params], ")", ["->", type], block ;
actor_decl     = ident, ["(", [params], ")"], "{",
                   { state_decl | handler_decl | upgrade_decl }, "}" ;
handler_decl   = ["async"], "on", ["@", "id", "(", uint32, ")"],
                 ident, ["(", [params], ")"], ["->", type], block ;
state_decl     = "state", "{",
                 { ["@", "id", "(", uint32, ")"],
                   ident, ":", type, "=", expr, [","|";"] }, "}" ;
upgrade_decl   = "upgrade", "from", uint32, "to", uint32,
                 "(", ident, ":", type, ")",
                 ["->", type], block ;
params         = ident, ":", type, {",", ident, ":", type} ;
type           = ident, {"::", ident}, ["<", type, {",", type}, ">"] ;
block          = "{", {stmt}, "}" ;
stmt           = "let", ident, [":",type], "=", expr, ";"
               | "return", [expr], ";"
               | "if", expr, block, ["else", (block | stmt)]
               | "while", expr, block
               | "match", expr, "{", match_arm, {",",match_arm},
                   [","], "}", [";"]
               | block
               | expr, [";"] ;
match_arm      = match_pattern, "=>", block ;
match_pattern  = "_" | "true" | "false" | ["-"], integer ;
```

This describes the bootstrap recursive-descent parser, NOT the final
language's full `struct/enum/match` expression grammar.
The top-level `@state_version(N)` is now explicitly parsed and
retained for Actors, and must be a nonzero `u32`. Duplicate attributes,
unknown attributes and `@state_version` on a function are rejected
instead of silently ignored. State field `@id(N)` and handler
`on @id(N)` must be nonzero and unique within their respective
Actor identities. A declared `upgrade from X to Y` must have
`0 < X < Y <= state_version` when `@state_version` is provided.
These are semantic source checks, NOT a finalized wire/state schema
compatibility or serialized-ABI policy.

### Expression precedence

Highest to lowest: call/member access; unary `-`, `!`, `&` and
prefix `await`; multiplication/division/remainder; addition/subtraction;
integer comparisons; equality; `&&`; `||`; assignment and
`+=`, `-=`, `*=`, `/=` (right associative). Parentheses group.
`&&` and `||` must short-circuit; evaluation order is left-to-right.
The scalar backend uses checked integer arithmetic and explicit
control-flow budget markers in loops. There is no general GC contract
or safe stack preemption of arbitrary native synchronous calls.

## 3. `match` control flow: newly implemented *statement* core

This release profile adds a deliberately narrow, executable
`match` **statement** for `bool`, `i64`, `u64` scrutinees.
It is NOT yet the full ADT destructuring, guard or value-producing
`match` expression shown in the long-term design plan.

```cer
module example;

fn status(code: i64) -> i64 {
    match code {
        0 => { return 200; },
        1 => { return 404; },
        _ => { return 500; },
    }
}

fn enabled(flag: bool) -> i64 {
    match flag {
        true => { return 1; },
        false => { return 0; }
    }
}
```

**Normative provisional rules for the scalar core:**

1. The scrutinee evaluates **once**. Comparisons occur in source
   order. An arm body runs only if its pattern matches.
2. Patterns are literal `bool`, signed-i64-range integer, or
   wildcard `_` only. An `u64` scrutinee cannot match negative
   integer literals. Full `u64` literal range support is still open.
3. Duplicate patterns, an arm after `_`, and type-incompatible
   patterns must be compile errors (`UnreachablePattern`,
   `PatternTypeMismatch`).
4. Exhaustiveness is mandatory. `bool` may cover both values
   without `_`; integer matches currently require a trailing
   wildcard even if the author lists many literals
   (`NonExhaustiveMatch`).
5. Every arm has its own lexical block and local bindings. Move/borrow
   analysis must conservatively merge the possible post-arm states.
6. `await` and upgrade Effects inside ANY arm must be scanned under
   the enclosing async/sync/migration restrictions.
7. MIR lowering must produce explicit typed equality and branches;
   unmatched edges of exhaustive boolean patterns cannot silently
   fall through, and every MIR basic block must end in a terminator.
8. Boolean and integer literal match support in native Actor handlers
   must use canonical state values, not raw native state pointers.
   This is still subject to the Actor state ticket and CodeImage pin
   contracts.

**Negative examples (expected diagnostic):**

```cer
fn missing(n: i64) {           // NonExhaustiveMatch
    match n { 1 => { return; } }
}
fn repeated(b: bool) {        // UnreachablePattern
    match b {
        true => { return; },
        true => { return; },
        _ => { return; },
    }
}
fn wrong(n: u64) {            // PatternTypeMismatch
    match n {
        -1 => { return; },
        _ => { return; },
    }
}
```

## 4. Actor and upgrade source profile

```cer
module game;

actor Counter {
    state {
        @id(1) count: u64 = 0,
        @id(2) active: bool = true
    }

    on @id(1) Increment(delta: u64) -> u64 {
        match state.active {
            true => { state.count += delta; },
            false => { state.count += 0; },
        }
        return state.count;
    }
}
```

The parser understands Actor declarations, handlers and upgrade
transitions. The current native core has narrower limits: synchronous
scalar state/parameters, no unverified FFI calls, and no general
Actor constructor arguments. Actor async continuations, provider
Effects, and state migrations have separate incomplete pipelines.
The reference form `on AddGold(...) -> Result<...>` is still a
**design example**, not the above scalar bootstrap feature.

## 5. Reserved design, not yet frozen or generally compiled

- Value-producing `match`, `enum` variant and `struct` declarations,
  destructuring patterns, guarded matches and exhaustive ADT matching.
- `let mut` / `var` mutable binding rules, const, closures, generic
  constraints, traits, dynamic dispatch, `Option`, `Result`, `?`.
- `spawn Player(...)`, `player.send Message`,
  `player.call Message(...).await?`, timeout, selector `receive`,
  supervision tree declarations and structured `scope` API.
- `upgrade from ...` migration effect legality, committed state
  migration ABI, **cross-release** schema-version compatibility and
  continuation safety. Local `@state_version` and numeric `@id`
  checks exist; stable ABI and actual V1/V2 migration execution are
  NOT guaranteed by the checks alone.
- Backend-independent lifetime semantics for borrows, allocations,
  drop glue, migration and async cancellation.
- Full import resolution, module/name visibility, overload rules,
  `String`/container runtime behavior and stable public ABI.

Syntax choices from the v2.2 roadmap should not silently become
normative just because an AST shape is accepted. Every subsequent
extension needs parser/HIR/effect/ownership/MIR/codegen coverage or
an explicit unsupported diagnostic at a known compiler phase.

## 6. Acceptance plan (not yet executed)

- Tokenizer: UTF-8 modules, malformed UTF-8 source, unterminated
  comments/strings, malformed pattern literal and integer overflow.
- Parser: dotted modules, nested matches, trailing commas, invalid
  arrows, invalid patterns, empty matches, unknown/duplicate attributes
  and preserved Actor state versions.
- HIR: pattern/scrutinee type compatibility, exhaustive bool and
  integer fallback, duplicates, unreachable arms, repeated/zero
  field and handler IDs and invalid upgrade version ranges.
- Ownership/effects: temporary borrows and moves in each branch,
  forbidding async suspension in synchronous/upgrade branches.
- MIR: one scrutinee evaluation, correct left-to-right tests,
  fail-closed unmatched edge, proper return/join terminators.
- LLVM: typed `icmp eq`, branch target correctness, native Actor
  payload rewrite before emitting signed guest core.
- Functional: boundary and random input agreement with reference
  interpreter, cross-platform ABI and hot-upgrade stress test.

All validations remain OPEN until actual builds, tests, fuzz and
runtime soak are executed at the user's final acceptance gate.


## Async/Actor follow-up (source-only)

The restricted scalar `match` syntax is now carried through the
continuation nesting scan and canonical source-plan fingerprint.
Typed async MIR lowers finite non-suspending match branches before
and after top-level await into bounded Conditional actions; it refuses
nested await, new frame locals inside branches, unbounded loops,
nonexhaustive scalar patterns and direct Actor-state references. The
native Actor async snapshot rewriter explicitly traverses match arms,
rewrites read-only `state.field` accesses to owned snapshot scalars
and rejects direct state mutation. The direct Rust and LLVM async
backends may consume this verified MIR profile; the legacy embedded
AST interpreter still fails closed. Post-await StateTicket CAS mutation
remains unimplemented; no build/test was run.


## Restricted post-await Actor state commit (source milestone)

A source-implemented provisional profile now recognizes **contiguous
top-level field writes immediately before a final returned scalar**
and only **after at least one top-level await**:

```cer
module game;
actor Bank {
    state { @id(1) gold: u64 = 0 }
    async on @id(4) Credit(delta: u64) -> u64 {
        let applied: u64 = await fetch(delta);
        state.gold += applied;
        return applied;
    }
}
```

The Actor LLVM generator strips the trailing writes from the native
continuation, which still returns `applied` exactly once.
`actor_post_await::split` produces a canonical typed
`AsyncStatePatchPlan` recording Actor type ID, schema version,
message ID, distinct target field IDs and scalar assignment rules.
The `ucellc` Actor async LLVM command emits
`actor-async-patch.bin`; the bundle packager must include its exact
bytes as `metadata/actor-async-patch.bin` in the SIGNED ARB. No loose
sidecar is runtime authority.

`ReleaseManager::prepare` validates that only a verified signed
release supplies patch metadata, that its schema matches, and that
the target message ID is present in the same signed Actor async
contract. `AsyncCommitSession` stores the ORIGINAL selected handler
ID, rejects a signed patch for a different handler, and calls
`poll_with_patch` through a single completed native result.
`ReleaseManager::poll_actor_async_patch` retrieves the signed plan
and submits a full candidate derived from the original ticket via
the existing mailbox-serialized `StateTicket` CAS. Intervening Actor
messages and hot migration cause a state conflict rather than
overwriting newer state or retrying an external effect.

Deliberately rejected until general transactional CFG codegen:
mid-handler state writes, writes before await, nested match/if state
writes, arbitrary RHS expressions, borrowed/native references,
non-scalar state patches, duplicate target fields, overflow,
multiple result expressions, and mismatched result/field kinds.
The original `Result<T,E>` and `?` syntax is still not universally
compiled; this is only a bounded scalar subprofile.

A signed patch metadata entry does not by itself solve provider-side
idempotency, async timeout ambiguity, multi-Actor transactions,
production Actor mailbox admission ordering or rollback floors.
The hybrid LLVM Actor generator has not yet adopted this patch
profile. No code or tests have been executed in this session.



## Signed conditional post-await CAS — limited v2 profile (source only)

The native `.cer` LLVM Actor compiler can now extract TWO
equivalent, bounded scalar state-update branches, guarded exclusively
by the final async **bool result**:

```cer
actor Bank {
    state { @id(1) balance: u64 = 10 }

    async on @id(4) Credit(amount: u64) -> bool {
        let approved: bool = await authorize(amount);
        if approved {
            state.balance += 10;
        } else {
            state.balance += 1;
        }
        return approved;
    }
}
```

An exhaustive `match approved { true => {...}, false => {...} }`
has the same semantics. Both arms MUST write the same distinct
stable field IDs with identical operators (`=`, `+=`, `-=`) using
literal scalar constants of the required types. The decision must
be the final returned bool variable, and a top-level await must
have happened earlier. More complex guards, one-sided writes,
nonconstant operands, extra awaits, branches that update different
fields, and native/borrowed state references fail closed.

The compiler strips only validated mutation code from GuestAsyncV1.
The exact final bool result selects the signed v2
`PatchInput::SelectBool { when_true, when_false }` operand inside
the Host's canonical candidate mapper. All state remains read-only
to the guest until the original StateTicket mailbox CAS succeeds;
a stale revision or code migration causes StateConflict, never
implicit Effect reexecution. Legacy v1 unconditional patch blobs
remain valid and canonical.

### Hybrid sync+async Actor release

`ucellc-actor::hybrid_llvm` now collects patch plans from up to
64 native asynchronous handlers inside one CodeImage and emits a
canonical, sorted `AsyncStatePatchDirectory` blob. The CLI writes
`actor-async-patches.bin` for packaging as
`metadata/actor-async-patches.bin` inside the SIGNED ARB.
Standalone async Actor emits `actor-async-patch.bin` as before.

`ReleaseManager::prepare` validates patch metadata ONLY from
the Ed25519-verified bundle, checks each patch's Actor state schema,
and verifies EVERY patched message ID exists in the same signed
`AsyncActorDirectory`. It rejects both single and multi patch
metadata entries appearing at once, duplicate/out-of-order IDs,
unknown handlers, wrong field types, incompatible result types
and unsigned source sidecars. Read-only async handlers require no
state patch entry. `signed_async_state_patch` selects by the
original source handler ID; `AsyncCommitSession` verifies that
ID before original-ticket mailbox CAS.

For **multi-field** conditional updates, the branches may list
independent fields in different source order. The compiler matches
fields by stable `@id`, rejects duplicate writes and mismatched
operators/types, and sorts the resulting signed patch plan by field
ID. This produces the same deterministic canonical plan regardless
of branch statement order. No live shared-state reads or external
calls are allowed in these patch operands.

**Status:** source-only implementation and added tests, uncompiled,
unexecuted and not released. Actual automatic ARB packager
inclusion, cross-platform native generation, signed multi-handler
Effect integration, complex nested CFG transactions and crash/lease
acceptance remain OPEN.


## Scalar function generics — native specialization profile (source only)

The compiler now accepts generic type parameter declarations on
**synchronous top-level functions**:

```cer
fn identity<T>(value: T) -> T {
    return value;
}

fn swap_first<A, B>(first: A, second: B) -> A {
    return first;
}

fn main() -> i64 {
    return identity(identity(17));
}
```

This is a **closed-world ahead-of-time monomorphization** profile,
not a shared runtime dictionary or a general trait system.
The parser retains bounded type parameters (1–8, no duplicates).
The monomorphization pass infers each concrete parameter solely
from the typed value arguments at the call site, instantiates
ordinary non-generic Function ASTs, substitutes all scalar parameter,
return and local annotations, rewrites all concrete call sites and
deduplicates identical specializations. The existing typed CFG MIR
and LLVM backend then emits distinct native functions with exact
`i64`, `u64` or `bool` ABI signatures. It does not call a
runtime interpreter. The maximum generated specialization count
per compilation unit is 256.

Supported: `fn id<T>(x:T)->T`, `fn pick<A,B>(a:A,b:B)->A`,
nested generic scalar calls, i64/u64/bool arguments inferred from
concrete variables/literals, and reuse of identical instantiations.

Not yet supported: generics on Actor handlers or async functions,
generic aggregates, traits/constraints, explicit type arguments
on call syntax, default type parameters, generic structs/enums,
recursion that creates unbounded instantiations, type inference
from only an expected return type, numeric literal inference into
u64 without an explicitly typed variable, or generic references.
Unsatisfied/contradictory inference and unknown non-scalar types
are hard compile errors; no silently erased type parameters.
Unused generic templates are not separately emitted as functions.

The CLI specializes templates **before** running HIR, effect and
ownership analyses. Standalone scalar MIR/LLVM emission also
specializes before native lowering. Unspecialized generic Function
ASTs are rejected by HIR/standalone MIR boundaries rather than
treated as a concrete symbol. Source-only parser, pass and LLVM
tests exist; no compilation or execution has been run.

This is the first completed source path toward generic compilation,
not completion of the planned general type system.


## Offline multi-file scalar modules — static native linking (source only)

Syntax now retains explicit `import` dependencies after a module
declaration and before top-level items:

```cer
// ROOT/app/main.cer
module app.main;
import app.math;

fn main() -> i64 {
    return twice(21);
}
```

```cer
// ROOT/app/math.cer
module app.math;
pub fn twice<T>(value:T) -> T {
    return value + value;
}
```

**Strict source-to-file rule:** module `app.math` maps to exactly
`ROOT/app/math.cer`. Imports are explicit, bounded (max 64 loaded
modules, 128 direct imports per parser, 1 MiB/file) and must form
an acyclic DAG. The project linker requires exact module-name
declarations, canonical paths within the source root, regular
non-symlink files and ASCII-safe module path segments. It never
fetches code from a network or dependency registry.

Only `pub fn` declarations can cross module boundaries. Same
module can call its own private functions. Calls may be unqualified
when a name resolves unambiguously from declared imports, or
qualified `app.math.twice(...)`. Missing/unimported, private,
duplicate and ambiguous names fail closed; a module cannot
implicitly use another file just because its source is nearby.

The linker resolves and mangles functions into unique LLVM-safe
native symbol names; it preserves generic templates for the
subsequent AOT monomorphization and then hands the linked program
to existing HIR, typed MIR and LLVM. No Python/Rust evaluator or
runtime function dictionary is involved. Non-root functions
carry a module-specific name; the selected entry module's
`main` is the actual executable entry point. A collision
between mangled names from different modules is rejected.
Unlinked import metadata reaching standalone HIR/MIR/LLVM is
rejected instead of silently ignored.

New compiler commands (source-only, not executed):

```text
ucellc check-project ROOT_DIR ENTRY_MODULE
ucellc emit-project-llvm ROOT_DIR ENTRY_MODULE OUTPUT.ll
ucellc build-project ROOT_DIR ENTRY_MODULE OUTPUT
```

The selected entry module MUST define a synchronous, non-generic,
zero-argument `main` with a unit or i64/u64/bool result; otherwise
project linking fails before LLVM emission. This initial project
profile intentionally builds an executable rather than a standalone
shared library.

A complete source example is in
`examples/module-project/app/main.cer`,
`examples/module-project/app/math.cer`. The project suite
contains positive native LLVM link, imported generic specialization,
private symbol access denial, ambiguous exports, circular
imports, invalid/mismatched file declarations and missing
dependency tests.

**Current explicit limitations:** only synchronous scalar
functions, no cross-module Actor/struct/enum/type imports,
no module aliases/globs, no binary dependency metadata,
no incremental compilation or package registry, no cross-module
hot-upgrade ABI and no Unicode module path mangling. These
profiles must be implemented and independently accepted before
claiming a full module system. All source/tests remain uncompiled
and unexecuted.


### Contextual scalar generic inference extension (source only)

Type specialization now uses the expected **result** type of
`return ...;`, explicitly typed locals, and ordinary callee
parameter types, instead of defaulting every positive integer
literal to `i64`. Therefore `let n:u64=id(7);` and
`fn f()->u64 { return id(id(9)); }` specialize `id<u64>`.
The compiler binds known nonliteral generic arguments first;
`same(7, typed_u64)` and `same(typed_u64, 7)` now choose the
same `u64` specialization regardless of argument order.

For nested calls, `same(id(7), typed_u64)` first infers the
outer `T=u64`, then specializes the inner `id<u64>`, avoiding
premature `id<i64>` creation. Comparison results `bool`
are not used as an operand type hint, since `id(7)==7`
must still select `id<i64>`. An unsafely coerced negative
integer cannot implicitly become a `u64`.

No templates are discarded while still referenced in a
`while` condition. Template calls in async/Actor handlers
are deliberately rejected until their ABI is implemented,
rather than linked to missing generated code.

### Ordinary unit-returning function calls

`fn ping(x:i64) { ... }` may be invoked as a standalone
`ping(5);` statement in native scalar functions. Typed MIR
emits `CallUnit` without a destination register; LLVM emits
`call void @ucell_ping(i64 ...)`. This also applies to
imported `pub fn ping` across native scalar modules.
Using a `unit` return value where `i64/u64/bool` is required
is rejected. This is a real MIR/LLVM ABI path, not a discarded
call or interpreter fallback.

Native module symbols now use reversible length-prefixed
segments to distinguish dotted module paths from literal
underscores, e.g. `app.math` and `app__math`.
This changes the experimental native symbol names; no stable
external ABI has been declared yet.

All source and positive/negative regression tests remain
uncompiled and unexecuted.


### Built-in scalar generic constraints (source only)

Generic declarations now permit a bounded built-in scalar constraint:

```cer
fn twice<T: Integer>(x: T) -> T {
    return x + x;
}

fn identity<T: Scalar>(x: T) -> T {
    return x;
}

fn bool_only<T: Bool>(flag: T) -> T {
    return flag;
}
```

Current permitted bounds:
- `Scalar`: `i64`, `u64` or `bool`.
- `Integer`: `i64` or `u64` only.
- `Bool`: `bool` only.
- Omitted bound: same scalar-only profile as `Scalar`.

The parser retains a bound for each generic type parameter. The
monomorphizer validates ALL generic declarations, even unused ones,
then checks each concrete inferred instantiation against its bound
before typed MIR/LLVM emission. A disallowed specialization such
as `twice(true)`, an unknown bound or invalid free type parameter
is a hard compile error. No dictionary ABI, runtime trait objects
or dynamic method lookup is introduced.

**Not implemented:** user-defined traits, trait method resolution,
associated types, where-clauses, generic structs or enums,
non-scalar `Option/Result` and `?` propagation. Source/tests
uncompiled and unexecuted.


## Tagged Option/Result and postfix `?` — typed front-end milestone

The parser accepts the following restricted generic sum types and
postfix propagation syntax:

```cer
fn read() -> Result<i64, bool> {
    return Ok(7);
}

fn compute() -> Result<i64, bool> {
    let n: i64 = read()?;
    return Ok(n + 1);
}

fn optional(flag: bool) -> Option<i64> {
    if flag { return Some(42); }
    else { return None(); }
}
```

HIR now models `Option<T>` and `Result<T,E>` as **distinct
parameterized types** (rather than erasing generic arguments into
an opaque name). It type-checks `Some(value)`, `None()`,
`Ok(value)` and `Err(value)` with an expected tagged sum
type. Constructors can nest and preserve the expected type through
parentheses. In this initial strict profile, a constructor needs
a contextual type such as an annotated local or a declared function
return; unconstrained `let x = None();` is rejected.

`?` has high postfix precedence and unwraps the success payload
only in a matching containing function return family. For
`Option<T>` it propagates `None`; for `Result<T,E>` it
propagates `Err(E)`, requiring the operand error type to equal
the enclosing function error type. The success type may differ
from the enclosing result success type. Use in non-sum functions,
a mismatched family or an incompatible error type is a compile
error. `Some/None/Ok/Err` names are reserved, not user-overridable
functions.

**Experimental ABI design (now partially emitted as native LLVM for a restricted synchronous profile):** `ucellc-mir::sum_layout`
defines a provisional, explicit one-byte variant discriminator
at offset 0 and a separately aligned payload region. For
`Option<i64>` and `Result<i64,bool>` the candidate size
is 16 bytes (8-byte payload alignment). `Option<bool>`
uses 2 bytes. Tags `0/1` identify each family's two variants.
No zero integer, null pointer or boolean sentinel encodes
`None` or `Err`, so full scalar domains remain available.
Invalid discriminants and excess nesting are rejected.

**Current native implementation boundary (new):** The
ordinary scalar MIR still rejects tagged signatures, but the
new, independent `ucellc-mir::tagged` and
`ucellc-llvm::tagged_llvm` implement an actual **restricted
synchronous aggregate LLVM path**. Tagged functions in a
compilation unit use exact `Option<scalar>` or
`Result<scalar,scalar>` signatures; native calls return
`{ i8, i64 }` for wide payloads or `{ i8, i1 }` for
bool-only payloads. A `?` compiles into a checked tag test,
early `Return(None/Err)` branch and a success-only payload
extraction. Malformed tags trap instead of becoming success or
failure by accident. The compiler's source-only tests check
the resulting typed CFG and LLVM text.

This is **not** full tagged-sum support. Mixed scalar/sum
function ABIs, nested sums, tagged arguments or local variables,
generic tagged functions, matching Some/None/Ok/Err patterns,
Actor/async continuation frames, dynamic imports, ownership
drops, and cross-module/stable C ABI are not implemented.
These profiles fail closed. Native source builds and executable
behavior have NOT been compiled or tested.

All new source-only tests are UNCOMPILED and UNEXECUTED.


## Native tagged MIR / LLVM AOT — source-only implementation milestone

Example in `examples/tagged-native/main.cer`:

```cer
fn read() -> Result<i64,bool> {
    return Ok(7);
}
fn main() -> Result<i64,bool> {
    let n:i64 = read()?;
    return Ok(n + 5);
}
```

The **typed** tagged MIR currently has `ConstI64/ConstU64/
ConstBool`, checked `Add/Subtract/Multiply/Neg`, scalar
`Equal/NotEqual`, `Not`, a typed direct tagged `Call`,
`Make` for Some/None/Ok/Err, `IsTag`,
`Payload` (with tag validation), and explicit
`Branch/Return` block exits.

The LLVM backend emits separate one-byte variant discriminants
with fully stored scalar payloads in aggregate values. When
`?` sees a failure, it returns a newly constructed None/Err
of the enclosing function type; when successful, it extracts
the actual typed scalar. For `Result`, the operand's E must
exactly match the outer E even when the Ok payload types differ.

An AOT executable `main` with tagged return has a **provisional
private process-exit policy**: successful Some/Ok returns exit status 0, while failure/None returns 1.
The scalar result remains available to callers within the compiled
module; it must not be confused with the process exit code. This is NOT
an inter-module or public native/FFI ABI. LLVM overflow intrinsics
guard arithmetic; invalid discriminants trap. `ucellc emit-mir`
and `emit-llvm` now both dispatch to this profile when tagged
return types are present.

The current profile restricts a compilation unit to synchronous
tagged-returning functions with scalar OR shallow tagged arguments,
explicitly typed scalar or shallow tagged locals, direct tagged calls, variant
returns, `?`, a limited checked expression set, and exhaustive
returning if/else. No sum values nested inside other sums, loops, pattern matching,
arbitrary CFG join, generic tagged functions, nested variants,
mixed scalar/sum return calls, async/Actor,
or ABI-stable cross-file linking yet. Unsupported operations
remain compiler errors, not ignored functionality.

Source example: `examples/tagged-native/`. Actual Rust
compilation, LLVM IR verification, clang execution, multiple
platforms, malformed input fuzzing, and native ABI acceptance
remain OPEN.


## Static cross-module tagged ABI and SSA verification — new source milestone

The original restriction "tagged sums cannot cross a module import"
has been lifted ONLY when every imported module is compiled into
**the same closed-world native LLVM image**. This is not a stable
binary module, DLL, FFI, distributed Actor, or CodeImage ABI.

A native tagged function may now accept:
- `i64/u64/bool` scalar arguments,
- shallow `Option<i64/u64/bool>` arguments,
- shallow `Result<scalar,scalar>` arguments,

and pass/return these typed values by value. A `let` statement
may contain an explicitly annotated shallow tagged aggregate
as a local; it can be forwarded to another tagged function or
used as the operand of postfix `?`. Nested sums, sum-valued
arithmetic, mutable aggregate locals, non-copy payloads, trait
objects and implicit drop are not included. Scalar payloads are
currently Copy values; this does not establish ownership rules
for heap aggregates.

The tagged MIR signature now contains `Kind::Scalar` or
`Kind::Sum` for every formal parameter. LLVM emits the
matching `i64`, `i1`, `{ i8, i64 }`, or `{ i8, i1 }`
argument type at both definition and call sites; a tagged
result retains the same verified aggregate return. The
existing HIR resolves e.g. `forward(Some(7))` using the
declared formal tagged type to select the variant family.

The tagged-MIR verifier now also enforces SSA-style register
single-definition and **availability on every predecessor path**,
with no cross-branch use of a value defined in a sibling branch.
The current backend only allows forward acyclic CFG and checks
each predecessor set before native LLVM emission. It rejects
undefined/redefined registers, invalid termination operands and
unreachable blocks, not only scalar type mismatches.

The `ucellc-project` static linker chooses ONE native result ABI
for the complete import DAG. Its limited tagged profile requires
every function to be synchronous, non-generic, with a shallow
tagged return; parameters may be scalar or shallow tagged.
Mixing scalar-return and tagged-return functions is explicitly
rejected until both backends share a typed heterogeneous-call
lowering. Source example: `examples/tagged-project/`.

This implementation has not been compiled, run, or exercised
through LLVM verifier/clang. Cross-file static source linking
must not be described as compatible hot-update code-image
loading, dynamic import or cross-platform stable binary ABI.


## Heterogeneous scalar/tagged native calls and forward-only CFG joins

The bounded synchronous native Tagged backend has advanced beyond
the initial all-tagged-return profile. Each native function now
stores its own **typed result kind**: `Scalar(i64/u64/bool)` or
`Sum(Option<scalar>/Result<scalar,scalar>)`. Both kinds
can be passed to or returned from ordinary direct synchronous
functions in one LLVM image, and calls use each callee's exact
`i64`, `i1` or `{i8,payload}` native signature. The
backend is selected if any function has a sum parameter OR
return. The original all-scalar MIR remains the default when
no tagged values are present.

For example, `fn twice(x:i64)->i64{return x+x;}` may be
called inside `Ok(twice(21))`; a `Result` function may
call `twice` after `load()?`. A **scalar-returning**
function may accept/forward tagged parameters, but may NOT
use `?` to propagate a failure, since its own return has
no compatible failure representation. Implicit sum-to-scalar
conversion is a hard compile error. Scalar `main` retains
the existing process-exit conversion, while tagged `main`
exits 0 on success and 1 on failure.

The same contract now extends to `ucellc-project`'s
closed-world imported functions. The static linker checks
all functions are synchronous and, in a tagged project,
non-generic with concrete shallow scalar or sum return and
parameter types. It does **not** promise dynamic linking,
cross-CodeImage ABI stability, hot reload compatibility or
C/FFI interop.

The Tagged MIR's `if/else` lowering also admits **fallthrough
and forward control-flow joins**. A branch can return early or
continue to a join; variables defined only in one arm cannot
escape its lexical scope. SSA verification intersects
definitions available on all predecessor paths. Nested
lexical blocks also restore their original local environment.
This profile still has no mutation-aware Phi values, loop
back-edges or general exception/cleanup control flow.

Added source-only native and multi-file demonstrations under
`examples/mixed-native/` and `examples/mixed-project/`.
Neither the Rust compiler, LLVM verifier, clang native execution
nor any unit/integration tests were run. No SQL dependency
was added to the language runtime.


## Tagged-returning functions: scalar match lowering (source-only)

A synchronous function returning shallow `Option<T>` or
`Result<T,E>` may now use the existing finite *scalar*
`match` patterns to select a tagged return or continue
to a common following block.

```cer
fn select(x:i64) -> Result<i64,bool> {
    match x {
        0 => { return Ok(0); },
        1 => { return Ok(1); },
        _ => { return Ok(x+1); }
    }
}
```

The new compiler path evaluates the scalar scrutinee once,
generates an ordered chain of typed `Equal` and forward
`Branch` instructions and emits LLVM `icmp eq i64/i1`.
Integer matches require a final wildcard for exhaustion;
boolean matches require `true/false` coverage or a final
wildcard. Duplicate literal patterns, wildcard arms before
the last arm and incompatible pattern/scrutinee types fail.

Arm-local declarations never escape their branch. If an arm
returns early, the others may still continue to a common
forward-only join, with SSA availability checked at that join.
There is no mutable-branch Phi inference or general loop
backedge support yet.

**Distinct limitation:** this is not tagged constructor
pattern matching. `Some(value)`, `None`, `Ok(value)`,
`Err(error)` patterns, binding/guard patterns and nested
ADT destructuring are NOT yet parsed/lowered here and remain
P0 open tasks. See `examples/mixed-native/matching.cer`.
Nothing has been compiled or executed.


## Tagged native scalar operator parity: checked integer division/ordering

The heterogeneous synchronous Tagged MIR additionally handles
typed integer `/`, `%` and `< <= > >=` across i64/u64
arguments and returns. Division and remainder emit an explicit
LLVM guard against a zero divisor. Signed division/remainder
also guards `i64::MIN / -1` (and its remainder counterpart),
which would otherwise yield undefined/poison LLVM behavior.
Both guards trap before the native `sdiv/udiv/srem/urem`
instructions. Ordering emits signed `icmp s*` or unsigned
`icmp u*` based on the concrete operand type, never a
platform-dependent default.

These code paths have source-level MIR/LLVM tests only.
No compiler invocation, native binary execution or runtime
fault testing was performed.
