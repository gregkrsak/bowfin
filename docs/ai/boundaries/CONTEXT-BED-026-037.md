# Bowfin Context Implementation Boundaries — BED-026 through BED-037

> Chronological milestone boundary appendices (`BED-026`–`BED-037`) moved verbatim from [`../BOWFIN_CONTEXT.md`](../BOWFIN_CONTEXT.md). See [`INDEX.md`](INDEX.md) for the complete boundary index.

## BED-026 execution addition (BD-041)

Frozen Draft 3 adds bounded `run` of the complete accepted ordinary MIR subset.
Source ingestion and the existing frontend/ownership pipeline are protected before
growth; an opaque checked artifact binds canonical HIR, MIR, and lowering origins.
Explicit frames and continuations preserve written evaluation order, moves,
short-circuiting, prefix mutations, and immediate widened named-range traps.
Execution is independent of specialized proof and harness evaluation. `check` and
`verify` retain their existing behavior. This is interpretation, not native code
generation or ordinary contract proof. APIs, limits, origins, and tool reporting
are documented in `docs/BOUNDED_EXECUTION.md`; excluded language boundaries remain
unchanged. General execution mechanisms beyond this frozen subset remain open.


## BED-027 cleanup decision (BD-042)

Frozen Draft 1 accepts RAII-like deterministic scope cleanup for canonically
resource-bearing owned values. Resource leaves have one fixed trusted non-fallible
release operation; records become resource-bearing structurally and clean their
resource-bearing fields recursively in reverse declaration order without a
user-authored destructor body. Every resource-bearing value is Move, but ordinary
Move values remain semantically inert at destruction. A move transfers the unique
cleanup responsibility; borrowing and loan expiry do not affect it.

Still-live owners clean exactly once on covered structured exits: block fallthrough,
implicit NoValue completion, value or NoValue return, break, continue, and future
typed recoverable propagation. Exited inner scopes precede outer scopes; locals
clean in reverse successful-initialization order before parameters, parameters
clean in reverse declaration order, and return-result ownership is transferred
before the callee cleans its remainder. Pending record construction owns each
successfully initialized resource-bearing field and, on future recoverable failure,
cleans the actual initialized set in reverse canonical field-declaration order.

Automatic cleanup releases authority only. Fallible flush, commit, publication,
durability, synchronization, and protocol completion remain explicit. Cleanup must
be represented through auditable validated MIR control flow, never runtime HIR
reconstruction or name-based destructor lookup. Range traps, configured stops,
integrity failures, host/tool failures, process termination, panic/unwind, and task
cancellation receive no cleanup guarantee from BD-042. The decision adds no partial
moves, non-Copy replacement, generalized projection, arbitrary destructor code,
resource API, effects system, heap, FFI, exception model, or temporary-lifetime rule.
The authorized BED-027 implementation supplies private canonical acquisition and
release descriptors, non-cloneable resource payloads, bounded shared cleanup plans,
explicit MIR scope entries/initializations/exits and protected return ownership.
Runtime activations retain actual successful initialization order; transferred
slots have explicit provenance distinct from vacancy. Pending construction tracks
exact field membership and a private bounded failure facility demonstrates abort
order without admitting source-level recoverable propagation. Cleanup stops retain
earlier effects and remaining owned payloads and cannot retry or publish success.
Undefined resource argument temporaries reject at canonical admission. Every
private fixture repeats canonical validation, ownership, lowering, correspondence
and opaque approval. Source syntax and ordinary resource-free accounting remain
unchanged. Implementation evidence and the exact predecessor inventory are in
`docs/engineering/BED-027-IMPLEMENTATION-LEDGER.md`; during K27-I01 only GitHub
Actions supplies authoritative executable evidence. Acceptance remains Greg's
decision and merge remains a human action.

## BD-043 owned Move replacement

Accepted BED-028 Draft 1 adds deterministic whole-owner replacement through existing
assignment syntax for available mutable owned Move locals. Exact record identity,
prepared checker rollback, target continuity, final loan expiry and relative loop
boundaries are authoritative. RHS results are protected before displaced cleanup;
new generations register in the target's owning activation. Old generations never
clean a newer occupant. Public records demonstrate inert replacement; private
synthetic resources demonstrate fixed canonical cleanup and identity conservation.

Earlier sections retain their historical restrictions; this narrowly refines their
direct-local replacement exclusion. References, projections, self-consuming
transforms, unavailable slots, loop-carried Move mutation, arbitrary temporaries,
user destructors and production resource APIs remain excluded. See
LANGUAGE_DECISIONS.md and the BED-028 implementation ledger for scope and
GitHub-executed evidence. Greg accepted and human-merged PR #65 as commit
`72c34593e79e7763ce16f0e18ad99595959a2454`, tree
`2b9339fbe21f705cb8c5722ff681c34680870490`.

## BD-044 expression temporary ownership

Accepted BED-029 Draft 2 gives admitted resource-bearing expression intermediates
explicit bounded ownership. Caller expressions share their source evaluation
region; callee statements and returns have their own regions. Record fields use
child regions, transferring into pending construction before child retirement.
Owned arguments evaluate left to right and transfer once on whole-call entry.
Remaining siblings retire in reverse successful creation order; complete aggregates
retain reverse canonical field-declaration cleanup order.

Results are protected before other temporaries retire and before locals, existing
assignments, returns, replacements or condition selection continue. Pending-field
transfer is the specified immediate-transfer exception. Static regions/sites and
dynamic activations/owners are distinct; temporary handles are neither LocalIds nor
borrowable places. Resource-free evaluations omit empty temporary machinery.

This refines earlier temporary exclusions only within BD-044. Temporary
borrowing, value-returning call statements, new recurring-while Move/reference
eligibility, unwind, rollback, custom destructors and public resource APIs remain
excluded. See the BED-029 implementation ledger for GitHub-executed evidence.
Greg accepted and human-merged PR #67 as commit
`5ce5dc5895efab7ba29a7cbc8e980ce58a7b24ab`, tree
`e95fb9e69d7554719d86d9662cf22cbf5151b84b`.

## Frozen BED-031 implementation boundary

Issue #72 Draft 4 adds exact ordinary `Result<success: S, failure: F>` signatures,
contextual Ok/Error/Err construction and a fixed exhaustive statement match. Error
and Err normalize to one canonical Error tag. The full ASCII case-insensitive
Result/Ok/Error/Err/match families are reserved, while only exact syntax spellings
are accepted. Every Result is Move and carries an independent unresolved outcome
obligation through locals, calls, nested payloads, branches and structured exits.
Cleanup and conditional Move unavailability cannot acknowledge it.

Finite owned bool/range/record/nested payloads, ordered variant plans, structural
cleanup-effect unions and actual machine-owned cells preserve active-only custody.
Manual propagation protects the complete outgoing Result before callee cleanup;
cleanup failure prevents delivery. Resource-free Results do not enable the private
resource catalog. No conditional Result initializer, raw named-range constructor
formation, reference/public-record/verified/harness extension, general enum/pattern,
`?`, conversion, unwind, retry, rollback or production resource API is added.
The implementation and ledger await independent review and Greg's acceptance.

## Frozen BED-032 implementation boundary

Frozen Issue #75 Draft 2 adds exact lowercase contextual `or return` only at an
ordinary Result-returning Value function's local initializer. The independently
typed inner Result and declared outer Result must share exact failure identity;
their success types may differ. Success initializes the original local in its
actual lexical scope; failure canonically rewraps the selected payload and uses
protected ordinary return, actual-scope cleanup and delivery after completion.
There is no synthetic owning match arm. Existing replacement generations yield
direct A → C → B versus explicit match A → B → C.

The existing ownership checker retains outcome/effect witnesses and all loop/loan
restrictions. Tool stops remain distinct from source Error. Contextual `or` remains
an identifier elsewhere; existing keyword aliases/trivia are preserved. No `?`,
conversion, nested propagation expression, conditional Result initializer, Result
replacement, verified/harness extension, unwind or resource API is added. The
implementation is authorized on its dedicated branch; independent review and
Greg's acceptance remain pending. Its exact baseline is the human-merged BED-031
commit 74c1bedc8f847ffaeb38ed4795ee91730e35b949, tree
2d0cc78b67a8cb69ea8feaff183dbf1b91938e63.

## Frozen BED-033 implementation boundary

Issue #78 Draft 2 is frozen; Greg separately authorized implementation on baseline
62023217b3f93e53cae302731643cbcea1fb3d17 (tree
3998bcad9b34d66e960b863eb20b7b78680da07d). The branch implements one explicitly
selected immutable sensor-demo catalog: exact nominal Reading 0..4095 and
SensorError 1..3, opaque Move Resource Sensor, canonical sensor_open/sensor_read
trusted calls and cleanup-only fixed release, all effects io. Operation-specific
grants remain separate from effects. Open Error is only 1/3; read Error is only
2/3 and preserves the Sensor. No selected catalog means no names or authority.

The defining source uses existing exact local `or return`. Owned helpers, protected
internal relay, shared observation, nested Results and structured cleanup reuse
the existing ownership/outcome/effect/temporary systems. Retire needs io for
residual cleanup; relay transfer alone does not. Mutable Sensor refs, conditional
Sensor initialization, replacement, record fields, representation/forging and
public live-Sensor egress remain excluded. Existing whole-Result obligations and
sealed private primitive cleanup are unchanged.

Explicit MIR plans and opaque approval seal catalog/profile/compiler/configuration,
grants, binding/signature/effect identities, roots, origins and custody. Only a
persistent ExecutionSession may invoke: its pre-reserved machine-owned receipt
holds actual binding payload before any fallible boundary; stopped sessions retain
unfinished responsibilities, protected Results and completed prefix. Terminal
Host/Limit/Integrity/trap/cleanup failure never becomes source Error or permits
retry/resume/unwind. Teardown is not successful release. The fixed deterministic
fixture is not hardware/FFI. BED-034's frozen completion specification now has an
implementation candidate, described below; acceptance remains pending.

CLI `run` and `audit` require `--profile sensor-demo` and an explicit --function
root; the static bounded audit follows sealed structural edges through empty-effect
helpers and both alternatives, disclosing grants versus reachable use and exact
release pairing without invocation. See docs/engineering/BED-033-TRUSTED-SENSOR.md,
its ledger and identity manifest for contracts, budgets, commands and evidence.
Implementation is not independent confirmation or acceptance; Sarah's exact-head
review and Greg's acceptance remain separate, and only humans merge.

### BED-034 frozen completion implementation candidate

Draft PR #83 implements consuming `sensor_finish(Sensor)` with exact
`Result<success:FinishReceipt,failure:SensorError>` and `{io}`. FinishReceipt is
nominal `1..1`, Copy source-formable status data, never proof or authority.
Only finish Error(3) is admitted. Both ordinary outcomes remain protected until
the exact fixed release succeeds. Pending completion custody and protected Result
are separate; terminal stops retain actual prefix and remaining duty with no
retry/resume/rollback or caller delivery. The existing checker, temporary, Result,
cleanup, effect and opaque approval systems remain the only authorities.

For this task GitHub Actions is the sole authorized Rust execution environment.
M0 used a fresh same-tree baseline gate; M5 is separately preserved before M6-M9.
See `docs/engineering/BED-034-COMPLETION-CUSTODY.md` and the implementation ledger
and manifest for source examples, exact boundaries, malformed controls, workflow
evidence and limitations. This candidate changes no Accepted decision or proof
claim and still requires Sarah's independent exact-head review and Greg's decision.

## Accepted BED-035 Stage I implementation

Frozen Issue #84 Draft 2 defines approved-MIR execution-engine equivalence.
Greg accepted the independently reviewed Stage I implementation, and human-merged
PR #85 as commit `c2910493ad5e04fb80f5cfa0ae8d3ee80be5d717`, tree
`a76e2ab68c8d2db094f1005906bdc24b6a9b8795`. The accepted implementation head
was `837fc99e2bbb241077d4b65b32a4103b6bf99362`. All four post-merge
build/tests/verify/docs workflows passed.

The engine contract is an immutable bounded view of the same opaque approved
HIR/MIR/origin/outcome/effect/cleanup/domain/trusted composite. Versioned semantic,
logical-accounting, cut, observation and replay identities are sealed into that
approval. Ordinary empty-effect calls, both alternatives and recursive closure
are included. No new checker or ownership authority is introduced.

Opt-in conformance sessions capture real interpreter history and final custody
under separate admission. Independent validation precedes one anchored injective
dynamic correspondence and Equal/Different/Inconclusive. Capture completion alone
is not validity. Private addressed replay supplies only already approved binding
behavior; it adds no public input ABI, profile, grant, source operation or resource.
Modeled Host, unmatched surviving physical Host and loss of the execution substrate
remain distinct. Terminal advance never resumes or fabricates source Error.

Structured rooted authority and bounded human presentation have separate evidence
accounts. Existing public preparation, run, session, audit, diagnostics and reporting
boundaries remain governed by their predecessors. Version-one capacity/scan charges
are logical compatibility facts, not a native ABI or a mandate for physical frames,
allocations or dead stores.

Sarah's reviews identified K35-I01 through K35-I04. The accepted repairs resolve
canonical ordinary origin rows, separate stored reference identity from live access,
bind queued/reached work to approved producer/operand/continuation relationships,
and make malformed-observation controls reach their named protections. Sarah's
final focused confirmation resolves I01–I04, assigns no I05, and reports the exact
accepted head ready for owner acceptance. The complete debug and release profiles
each execute 2,112 identities with zero predecessor migrations.

No native backend, target, ABI, layout, emitter, linker, optimizer, runtime ABI,
transport, serialization, signing or packaging is selected. Native installation,
actual optimized/unoptimized comparisons and native physical-failure evidence
remain mandatory deferred Stage N work requiring a separately authorized BED.
Stage I acceptance and merge do not authorize Stage N. See
`docs/engineering/BED-035-STAGE-I-LEDGER.md` and its evidence manifest.

## BED-037 — Commentless-source documentation lint implementation candidate

BED-037 Draft 2 is frozen in Issue #115 at baseline
`ac0382ea2299388a3557839316a8feeeed6d6990`. This candidate implements a default
`commentless-source` warning from lexer-authoritative comment presence and parsed
source eligibility, with explicit allow/warn/deny controls. It makes no comment
quality or new language-semantics claim and creates no new BD.

The independent lint-report ceiling defaults to 65,536 bytes, supports at most
1,048,576 bytes and uses `--max-lint-report-bytes`. It is a ceiling rather than an
up-front allocation: the complete record is sized before requesting only its
actual payload. Facts remain owned fixed metadata outside semantic and opaque
execution artifacts. Existing semantic APIs remain nonprinting.

Command-specific primary checks precede the lint gate. Ordinary entry admission,
selected-profile session state and authority-audit preflight are retained across
the gate without duplicate admission. Denial or incomplete required-warning
delivery prevents the prohibited operation; partial and emergency output never
authorize execution. Existing result/audit accounts and run/verify distinctions
remain unchanged. Independent implementation review and Greg's separate
acceptance remain required; this candidate does not authorize a merge.
