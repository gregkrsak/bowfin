# Bowfin Architecture Implementation Boundaries — BED-028 through BED-035

> Chronological compiler and execution boundary appendices (`BED-028`–`BED-035` / `BD-043`–`BD-044` and `BED-030`–`BED-035`) moved verbatim from [`../ARCHITECTURE.md`](../ARCHITECTURE.md). See [`INDEX.md`](INDEX.md) for the complete boundary index.

## BD-043 owned replacement

Canonical typed Assign metadata distinguishes Copy writes from owned record
replacement without names. HIR publication checks target/function membership,
mutability, owned category and exact RHS type. The single ownership checker wraps
Move replacement in a prepared-entry transaction and installs an operation-local
non-consumption restriction at canonical consume. This is neither a synthetic
loan nor a second ownership map. Final expiry/exclusivity and current-loop header
checks preserve existing borrowing and relative iteration rules.

Structured lowering emits a compound ReplaceOwned MIR operation with LocalId,
RecordId, declaring ScopeId, canonical cleanup-plan reference or inert marker,
complete RHS and replacement origin. Lexical scope metadata also binds inert
replacement targets. Functions without replacement preserve their existing
metadata boundary. Existing admission envelopes bound descriptors and lexical
vectors; opaque deterministic HIR/MIR/origin correspondence is the execution gate.

Dynamic histories identify initialization generations independently of frame/local
slot associations. Activation identities distinguish recurring static scopes.
Discharged history entries cannot clean a later occupant; a live entry must match
the slot's current generation. Frame-associated prepared contexts form a bounded
stack for recursive RHS calls. Their protected results are separate from protected
returns, pending fields and cleanup cursors. Both new and displaced payloads and
all metadata capacities participate in prospective storage accounting.

Runtime replacement evaluates, protects, reserves, detaches, discharges, then
publishes/registers. The final slot installation, association update and reserved
history append are one allocation-free transition. No source continuation runs
between them. Failures retain actual payload holders and completed release prefixes;
history, vacancy and release attempts are never counted as completed responsibility.
The executor consumes MIR authority and does not reconstruct ownership or HIR scopes.
Public resource APIs and all frozen non-goals remain excluded. Evidence and precise
CI identities are recorded in `docs/engineering/BED-028-IMPLEMENTATION-LEDGER.md`.

## BD-044 temporary custody and authority

Fallible canonical MIR metadata binds source evaluation ordinals, regions, sites,
canonical types/plans, destinations and creation/transfer/cleanup/retirement origins.
Ordinals include resource-free predecessors, while empty regions are omitted. MIR
points bind source regions across CFG blocks; conditional initializer leaves finish
the same activation. Region/site identities are separate from LocalId and Place.
Exact HIR/MIR/origin correspondence and opaque approval seal the complete protocol;
bounded validation rejects malformed tables before following their references.

The machine lazily allocates temporary state. Each dynamic activation contains
explicit Owned/Transferred/Cleaning/Cleaned custody and payload holders. Operand
handles identify owners without duplicating payloads. Combined prospective growth
is checked before detachment where feasible. Whole-call entry publishes an explicit
callee frame before incremental parameter transfer; a stopped partial entry retains
both published parameters and untransferred arguments, without executing the body.

Completion protects results before reverse sibling retirement. Return and replacement
results use their existing dedicated holders. Local/assignment/condition completion
uses activation protection until publication or selection. Pending fields receive
immediate canonical membership before child retirement. Existing cleanup cursors
retain a stopped leaf and completed prefixes. Vacancy is checked against explicit
custody and never substitutes for it. Fresh activations distinguish repeated source
regions; no host destructor implements Bowfin cleanup. Capacities and payload storage
are bounded and charged without counting non-owning handles as duplicate payloads.
Resource-free paths retain their previous accounting. The BED-029 ledger records
identity-sensitive tests, independent artifact mutations and private allocation probes.

## Frozen BED-030 explicit effects implementation

Canonical bounded sets and immutable declaration origins pass from raw contextual
clauses through collected ordinary signatures, HIR and MIR. Complete declarations
make forward and recursive edges checkable without traversing callee bodies or
computing inferred minimum contracts. Both call forms and all structural branches
contribute; strict supersets remain part of the API. Verified/harness metadata and
proof behavior are unchanged.

Trusted operation and bound-function contracts must agree exactly. Canonical
cleanup plans derive leaf release effects and memoized aggregate unions. A separate
may-custody product inside the existing successful ownership checker records
realization holders, types, kinds and origins. It does not grant move/loan permission
or use ConditionalMove, vacancy or runtime events as an authority oracle. Branch
residual custody, terminal evidence and short-circuit skip alternatives remain
distinct from usability. Return transfer precedes remaining-owner cleanup; existing
replacement generations and temporary/pending/parameter transfers retain their order.

Successful checker output is attached to MIR and retained immutably by opaque
approval. Bounded validation checks each independent contract/summary/site/origin
copy, exact deterministic lowering and compilation identity. The machine consumes
validated custody and plans without rerunning ownership or effect analysis. Fixed
effect identities and admitted supersets do not generate runtime events.

Only Ordinary exists in production. Test-only Approved Abort templates admit the
whole pending stack's initialized canonical membership and derived effects before
approval, binding exact frame/pending identities, stack depth, construction and
in-progress field sites and origins. Runtime checks every binding before attempting
any release. Primitive fixtures are separately sealed and make no unchanged-source
claim. Ordinary traps/limits/Integrity/Host stops add no cleanup edge. Retained
metadata, recursive derivations, diagnostics and validation fit conservative checked
work/storage envelopes; detected fallible allocation failures remain Host.

The implementation ledger and identity manifest record GitHub-executed milestones.
Specification freeze does not constitute independent implementation acceptance.

## Frozen BED-031 Result identities and custody

Result syntax uses a bounded flat postorder type graph, interned as ordered
`ResultTypeId` payload pairs. The canonical two-tag enum has no Err alternative;
both source failure tokens normalize before AST publication. Constructors and
statement matches have distinct AST/resolved/HIR forms. Result is a ValueType,
never a RecordId or ReferentType. Complete tables, including unused rows, reject
invalid IDs, duplicate pairs, cycles, foreign payload categories and depth violations.

The existing ownership checker carries pending outcome facts independently of
availability and cleanup custody. Its successful analysis retains an append-only
bounded witness trail across branch snapshots. Transfer destinations, constructor
and pattern roles, bindings, origins and validated exits are sealed with the
original HIR. Opaque approval compares independently retained witness copies and
exact HIR/MIR/origin products; execution reruns neither ownership nor exhaustiveness.

MIR has a canonical Result dispatch terminator and explicit selected-binding
transfer, with match/pattern origins and normal lexical arm scopes/exits. Temporary
sites independently retain Result-plan identities even for cleanup-inert wrappers.
Variant plans reference shared record or nested Result plans in ordered roles;
resource-bearingness and unioned effects are separate from nested plan identity.

A lazy, flat machine cell table owns actual active Result payloads. Non-cloneable
operand/slot handles refer to cells and never duplicate payloads. Cells stage before
payload evaluation, retain constructor correspondence to approved MIR, and pass
through active, match-protected, consumed or delivered states. Nested cells have
exact parent links. Reservation precedes detach; dispatch protection precedes
binding reservation and transfer. Calls and protected returns retain those cells
through all fallible transitions. Cleanup-inert Results do not activate the resource
catalog. Ordinary range-field records retain their public representation in Result
regions through separate inert field staging. The public output is a bounded flat
active chain with one Bool/range/record leaf; private resource results cannot cross
the public execution boundary. Only sealed primitive/protocol authority traverses
a whole wrapper for active-payload cleanup.

## BED-032 contextual local propagation

AST/resolved Let retain optional exact phrase/binding spans. Typed Let retains an
approved propagation mode binding inner/outer ResultTypeIds, exact failure type
and source origins; local type is the inner success type. No expected Result type
is supplied to initializer synthesis. Table-aware publication and bounded shape
validation independently check function/local/type/origin relationships.

The existing ownership checker consumes the input through an explicit propagation
transfer witness. A failure-state snapshot removes bypassed suffix finite uses,
checks all remaining outcomes/holds and records existing return cleanup effects.
Only success initializes the original local and flows into the suffix; nested
Result obligations remain independent. No synthetic arm reduction or second checker
is used. Runtime tags never establish static authority.

Structured lowering emits Propagate and ForwardError terminators plus the existing
selected binding transfer. Success continues the same lexical scope; only Error
has ordinary function-return exits. Canonical declaring ScopeIds are derived while
structured HIR is present even when no runtime cleanup Flow is needed. No owning
activation is invented. Replacement metadata keeps the target's original scope.

The flat cell table retains incoming protection and active payloads. Forwarded
Error cells bind their type/tag/origin to the approved ForwardError block; ordinary
constructors retain their approved temporary-site identity. A bounded tagged scalar
keeps this distinction in the predecessor cell footprint. Receiving capacities
are reserved together before detachment; commit allocates nothing. Existing
protected return/cleanup machinery prevents early delivery and retains stopped
payloads. Inert paths activate no resource catalog.

Bounded MIR validation carries typed PlanError internally, including traversal
and cleanup-validation allocation failures. The legacy read-only validate API
only adapts diagnostics; execution approval uses variants rather than matching
diagnostic text. Exact deterministic HIR/MIR/origin comparison and immutable
outcome/effect witnesses seal both branches and generated transfer sites.

## BED-033 selected trusted catalog and persistent invocation custody

Immutable Selection enters collection before signatures. Compilation-scoped
ResourceTypeId and TrustedOperationId are distinct from RecordId and FunctionId;
imported named ranges retain canonical RangeIds and Catalog declaration origins.
Every row, including unused/denied rows, is bounded and validated. Typed TrustedCall
and trusted-argument destinations reuse the existing argument, hold, ownership,
outcome, custody and temporary systems. CleanupType distinguishes Record/Resource;
Result variant plans carry Resource children without changing private whole-wrapper
cleanup authority. Resource slot moves use the existing Transferred state.

Approved runtime metadata is independent of HIR: exact target/compiler/catalog/
profile/configuration, grants, bindings, contracts, roots, complete structural edges
and MIR invocation/site/receiver/origin correspondence are retained and independently
compared by opaque approval. Trusted runtime meaning uses only those contracts.
There are no synthetic ordinary stubs, fabricated ParameterIds or fallback dispatch.

ExecutionSession is the sole production installer of binding state. Its inline
stopped/complete status retains the machine through reporting. Before invocation,
combined capacities cover the receipt payload, fresh token slot, Result cell and
provenance, operand, immediate temporary registration, audit prefix and stopped
diagnostics. The binding constructs its non-Clone Sensor directly in the owned
receipt. Malformed or stopped publication keeps it there; allocation-free commit
moves it into the live token table and publishes the sole non-Copy logical ticket.
Trusted Result authority records actual invocation provenance. History is never
physical ownership. Fixed release consumes exactly the matched token only on
success. Every later stop retains protected values and unfinished cleanup; repeated
advance borrows the recorded outcome without execution or implicit cleanup.

A static bounded authority renderer follows sealed structural edges from explicit
roots using bounded visited storage, independent of direct-effect filtering or
fixture trace. It records complete contracts/configuration/grants/bindings, source
and catalog origins, acquisition/release pairing and possible cleanup sites. Audit
scratch/output and retained session storage share one conservative envelope;
rendering is read-only and failure cannot alter a recorded outcome. Existing bounded
reader/preparation and CLI diagnostics are reused by explicit profile run/audit.
Private cfg(test) controls act only at genuine allocation/receipt/cleanup/reporting
boundaries. No second ownership/effect checker, host registry, FFI, device proof or
BED-034 fallible completion was introduced by that baseline. Independent
review/acceptance remains separate. The later candidate is described below.

## BED-034 completion implementation candidate

The frozen Draft 2 candidate adds one owned completion row and singleton nominal
FinishReceipt status range to the same closed catalog. Existing row origins remain
stable. The successful ownership consume gate emits a distinct invocation holder
in its existing cleanup-effect evidence; it is not a source Place or move permission.
MIR-associated approval independently seals current input, completion holder,
protected-result role, exact release, effects/grants, origins, destinations, phases
and event identities. No checker is duplicated and runtime dispatch is ID-bound.

One pre-dispatch envelope reserves provenance, Result and temporary capacities,
events, fixed cleanup work and actual diagnostic backing storage together. The
current owner may be a protected helper return and is never restored to a historical
local. A pending protocol retains the logical ticket while the physical Sensor
stays in the session token table. The inert ordinary outcome occupies a separate
CompletionProtected Result cell. Fixed release uses the existing cleanup cursor;
only its success enables the delivery continuation. Session realm, fresh invocation,
frame and production identities are validated independently of payload shape.

Terminal stops retain exact prefix, current responsibility and protected outcome;
repeat advance cannot run any continuation. Source-formed receipt data is not
execution evidence. Static rooted audit discloses possible finish and release-only
sites and independent effect derivations without running a binding. Actions-only
conformance, malformed controls and measured finite-fixture bounds are recorded
in the BED-034 engineering guide, ledger and manifest. This is an implementation
candidate awaiting independent review and acceptance, not a new proof guarantee.

## Accepted BED-035 Stage I implementation

Frozen Issue #84 Draft 2 and directive 6296001700 govern the implementation
developed from baseline 5f28977a42a7df1817e5cac46b3f6660a38435d3.
Greg accepted the independently reviewed Stage I head
837fc99e2bbb241077d4b65b32a4103b6bf99362, and human-merged PR #85 as
c2910493ad5e04fb80f5cfa0ae8d3ee80be5d717 with tree
a76e2ab68c8d2db094f1005906bdc24b6a9b8795.
`execution::contract::Contract` borrows the same checked executable, consumes its
canonical/opaque gates, indexes exact MIR operands/sites and builds bounded
structural ordinary closure. `Approval` seals semantic/accounting/cut/observation/
replay schemas and the version-one compatibility schedule. Accounted predecessor
runtime structs/enums are not expanded for conformance instrumentation.

`execution::conformance::Session` retains the actual ordinary or selected-profile
interpreter session. Pre-reserved flat Copy evidence records contain metadata,
never owning Sensor tokens, recursive heap payloads or release authority. Actual
slots/continuations/counters, aliases, Result parents and active payloads,
initialization/generation/scope associations, pending/replacement/temporary custody,
receipts/provenance/completion, protected outcomes and event histories are observed
read-only. Transit markers describe primary local custody without creating it.
Failure of capture leaves the primary execution intact. `completeness()` reports
capture status only; independent validation and comparison establish evidence.

`conformance/compare.rs` validates both full traces and final censuses before one
bounded forward/inverse correspondence. Exact static IDs are not alpha-renamed.
Dynamic IDs preserve ancestry, alias equality, sole holders, generations, resource
birth and release/delivery association. Missing coverage or budget yields
Inconclusive, never truncated equality. `conformance/replay.rs` is a private
conformance context, not a public source/runtime input interface. It binds the
same approval and canonical site inventory, retains logical activation ancestry
and per-site occurrences, and supplies only admitted selected binding responses.
Its metadata is pre-admitted separately; no fallible observer allocation is inserted
inside an atomic handoff. Positive logical receiving growth has an abstract Host
cut after its storage gate; a physical allocator callback is not its identity.
Open/read keep a shorter phase set around atomic publication. Completion preserves
consumed input, committed prefix, protected Result, fixed release and non-delivery
as distinct existing phases. Repeated terminal advancement consumes nothing.

`conformance/authority.rs` adds bounded typed rooted static content from sealed
facts, independently of runtime events and text. Full catalog/grants, structural
edges, operations, plans, effects and possible cleanup remain inspectable. Its
bounded summary renderer is an evidence presentation and never replaces primary
execution. The existing public `audit::render` path and predecessor byte/work/storage
boundaries remain unchanged. Logical execution, observation/comparison, replay,
structured audit, renderer, physical resource and provenance domains stay distinct.

M5 is preserved at e31f6104d8222ee201bc392a3daf87bcb03734ab, tree
34466f3032475e6b03931f59e61e712fab3b54e2, with every applicable Actions workflow
successful before M6. Independent full bool/fuel traces, protocol expectations,
semantic-defect controls, malformed independence and finite cut enumeration are
recorded in the engineering ledger/manifest. Exact BED-034/033/032 predecessors,
opaque-authority doctest and affine cases are reconciled in debug/release Actions.
No local Rust execution is used. No native implementation, physical optimized
execution or portable artifact identity is claimed; B35-P10 remains Stage N.

### Accepted BED-035 observation-validation repairs

Sarah's first Stage I review identified K35-I01 and K35-I02. The first repair
resolves source-global FunctionIds through the actual ordinary MIR/origin row.
Stored reference bits retain exact canonical initializer, alias/transfer and
caller-argument identity after last use without implying a current loan or forcing
an owner to remain available after lawful Move. Reached access and held operands
still require available referents. Bounded initialization/Move history distinguishes
repeated borrow-site executions and rejects duplicate or resurrected exclusive
representations. This metadata is not a lifetime engine; the existing ownership
checker remains the only loan authority.

Sarah's next confirmation resolved I01 and retained the I02 lawful positives while
identifying I03 and I04. The final accepted repair binds queued operands to approved
producer transitions and preserves each validated queue until reached consumption.
Canonical cursor, parent, operand-order and continuation relationships supply
authority independently of two observation fragments agreeing. Private controls
separately discriminate Seal, Control, Operand, Queue, Duplicate, Resurrection
and Access; the prior seal-masked evidence claims are explicitly withdrawn.

Sarah's final focused confirmation resolves K35-I01 through K35-I04, assigns no
K35-I05, and finds the exact head ready for owner acceptance. Complete debug and
release profiles each pass 2,112 identities with zero predecessor migrations.
The repair changes no frozen semantics, public API, source ownership/lifetime rule,
primary interpreter behavior or Stage N boundary. Post-merge build, tests, verify
and docs workflows all pass on c2910493ad5e04fb80f5cfa0ae8d3ee80be5d717.
