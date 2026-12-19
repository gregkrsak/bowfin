# Bowfin Architecture Implementation Boundaries — BED-018 through BED-027

> Chronological compiler and execution boundary appendices (`BED-018`–`BED-027` / `BD-033`–`BD-042`) moved verbatim from [`../ARCHITECTURE.md`](../ARCHITECTURE.md). See [`INDEX.md`](INDEX.md) for the complete boundary index.

## Structured early return ownership boundary (BED-018 / BD-033)

The existing parser/AST → resolver → types → typed HIR → ownership → MIR pipeline
is unchanged. The resolver validates lexical terminal suffixes, including for
publicly constructed ASTs. Types establishes no structural closing-brace
fallthrough after consuming loop-local transfers and exactly types every return
before ownership. A while always contributes its condition-false path; constants
do not prove completeness or termination.

Backward finite summaries use `finite_before(return E) = finite_uses(E)`:
all bypassed continuations are excluded before analyzing preceding operations.
Separate current/enclosing recurrent LoanId obligations remain authoritative
throughout operand evaluation. Private terminal-return context, independent of
Transfer::Return, bypasses only the pre-existing owned non-reference Move gate
inside the actual operand tree. Availability, loans/provenance, reference gates,
call/write holds and all other checks remain authoritative.

The return transaction snapshots only after operand-summary installation and
ordinary expiry, before enabling terminal permission. Nested evaluation and final
fallible hold validation roll back to that exact entry on failure. Permission is
restored on both outcomes. Return flow has no local successor; its state is never
joined or normalized to a loop header/false exit. Actual surviving branches keep
their own effects. Mixed return/break/continue works in the existing bounded
structured checker; there is no synthetic function-exit ownership state.

Whole-body structural MIR lowering reuses existing Return, Branch and Goto.
All-terminal conditionals have no join and no synthetic final Return. Existing
MIR validation is semantically unchanged, including cycle support and no claim
that execution reaches a Return. No second checker, generalized CFG/fixed-point
ownership engine, SSA/phi nodes, reborrowing, destruction or backend is added.


## No-value result and completion boundary (BED-019 / BD-034)

AST/resolution/signatures/HIR represent `NoValue | Value(T)` using an optional
result payload (`None` means NoValue, never inference). Expression and value
types have no unit/void case. Distinct bare-return and named-call statement
nodes preserve source structure and spans. Typing uses canonical FunctionId
signature metadata to reject wrong return forms and call positions, including
public-AST construction, before ownership. The compile_source result remains
canonical typed HIR; MIR inspection remains downstream through mir::lower.

The existing ownership checker handles statement calls with a complete
prepared-entry transaction including all arguments, holds, release, expiry and
final balanced-hold validation. Both finite-use and recurrent-reference traversals
inspect arguments. Nested calls release only their own holds. Bare return installs
empty finite liveness, expires, snapshots, validates, and terminates; failure
restores that prepared snapshot. It has no operand or BD-033 terminal permission.
Recurrence, loan provenance, reference availability and holds remain unchanged.
Top-level NoValue fallthrough validates balanced holds without synthetic exit
state, repair or cleanup. BD-033 value-return transactions are preserved.

MIR adds CallNoValue statements with canonical typed arguments and ReturnNoValue
terminators. Live top-level tails complete only for NoValue functions; nested
braces remain local fallthrough and all-terminal branches create no extra block.
Validator traversal checks every call argument for unlowered conditional values.
No result expression/local, second checker, CFG ownership solver, fixed point,
execution, destruction or verified-path expansion is implemented.


## Ordinary record expression boundary (BED-020–021 / BD-035–036)

Source AST records contain ordered, individually spanned field declarations.
RecordConstruct retains a vector of individually spanned textual field entries
and their expression children, plus a constructor-identifier span. Existing source FieldAccess remains source
oriented. Contextual syntactic recognition distinguishes field-colon construction
from an identifier condition followed by a statement block; final binary/unary
operands and verified contract/body boundaries preserve block parsing. No parser
type-name lookup is used. Malformed value-position constructions receive targeted
messages. Reference, temporary and nested projections remain unsupported.

Resolution selects canonical RecordId/FieldId for construction and resolves a
field-read owner to ParameterId/LocalId. For inferred locals, existing typed
lowering finalizes field membership through that owner's actual RecordId; no
second inference engine or post-HIR spelling lookup is introduced. HIR represents
RecordConstruct { record, fields: Vec<RecordFieldInit> } and
CopyFieldRead { owner, record, field }. Canonical record.fields follows declaration
order; each construction.fields follows written initializer order. FieldId allocation
is in declaration order. Membership/duplicate checks precede completeness, then
exact typing of every initializer in written order. The construction type is that
exact record; each initializer/read result is its exact selected field range. No harness BindingId or anonymous LocalId models fresh results.

`types::check` invokes `Program::validate_record_expressions` at typed-HIR
publication before ownership. This crate-private, table-aware invariant boundary
first validates every declaration table, including unused records and fields,
with nonempty field vectors, unique IDs and spellings, reciprocal exactly-once
membership and valid named-range types. Checked indexing rejects malformed tables
without panic or repair. Expression validation then checks complete unique
construction sets, canonical owner eligibility/function membership, record/field membership,
exact result/initializer metadata and ordinary-versus-verified representation,
recursively enforcing existing conditional-value positions. It performs no
inference, ownership evaluation or generalized validation framework.

The single existing ownership checker evaluates construction children inside
its complete-expression transaction. BD-033 and BD-034 enclosing transactions
retain their original prepared-entry boundaries. A dedicated non-consuming
Copy-field-read operation checks availability/exclusive whole-record loans and
accounts for the written root use; it never records a transfer, field place,
field loan or independent provenance. Shared loans remain protected by their
existing finite/held/recurrent requirements. Construction participates in both
finite-use and recurrent-reference traversal. Reads are Copy activity in recurring
conditions; recursive construction evaluation rejects non-Copy construction there.

MIR retains these typed trees and canonical IDs without new statements or
terminators. Its structural validator descends every construction child through
all expression containers, statements and terminators, rejecting hidden conditional
values and residual verified projection representations. It does not re-prove
canonical relationships without HIR tables. Ordinary operations are not executed
or proven; the specialized verifier and literal harness path remain single-field,
with explicit eligibility gates before scalar selection. No ordinary construction
becomes a harness binding. Construction completion adds no balancing stage or
hold and never releases inherited operation holds. All entries evaluate inside
the existing expression transaction in written order, preserving BD-033/BD-034
rollback and exact loop recurrence protections.


## Contextual literal publication boundary (BED-022 / BD-037)

`types::check_value` is one bounded literal-aware check shared by ordinary value
returns, both call forms, direct assignment, write-through and record initializers.
Its exact canonical expectation comes only from existing signature/target/field
metadata. It directly compares represented i64 literals with inclusive bounds;
otherwise it invokes unchanged expression synthesis and strict exact-value checking.
It never passes an expected type into general recursive synthesis or retries it.
AST, resolution, numeric parsing and canonical tables remain unchanged.

HIR adds FormedRangeLiteral(i64), with identity stored once as ExprType::Range(id).
Raw IntegerLiteral retains its expression-only tag. The existing publication walker
validates both tags, checked canonical range lookup and inclusive formed bounds,
recursively across all containers and statements; formed verified nodes reject.
Ownership explicitly treats formed leaves as zero finite/reference uses and no
state/provenance effects. Existing transactions and operation completion still run.
MIR clones these typed leaves and checks structural discriminator/type consistency,
without range-table or bounds claims. No extra statement, owner, temporary, CFG
edge, pass, rollback engine or ownership mechanism is introduced. Specialized
verified constants and harness scalar literals remain isolated.


## Direct field-operation boundary (BED-023 / BD-038)

AST FieldAssign keeps textual root/field names and their spans, the complete RHS
and statement span. Resolution lexically resolves the root and complete RHS before
typing; it retains a ParameterId long enough to give a targeted Type diagnostic.
Typing classifies local category before mutability, selects the actual record's
canonical field and applies existing exact/contextual value checking at that field.
HIR CopyFieldAssign carries LocalId/RecordId/FieldId and all source spans. The
existing table-aware publication pass checks canonical containing-function/local
identity, mutability, owned record type, reciprocal field membership, valid range
metadata, exact RHS type and all recursive expression invariants without repair.

The existing ownership checker counts/discovers only RHS uses, never a synthetic
target use. One bounded prepared field-operation snapshot wraps ordinary expression
evaluation, expiry, non-consuming availability and whole-record mutable-conflict
checks. It neither reserves the target nor creates a loan/hold. On failure the
prepared entry is restored exactly; on success lawful RHS moves/expiry/allocation
remain committed. Enclosing transactions keep their distinct entries. The write
adds no ownership state, transfer, field availability/provenance/loan or terminal
permission. Finite/held/recurrent liveness, nested frames, stable backedges and
actual-return-only terminal permission remain unchanged.

MIR CopyFieldAssign retains the canonical IDs and full typed RHS in source order.
Its validator checks RHS named-range shape and every recursive child, not canonical
HIR table facts. No setter, reconstruction, generalized place, new terminator,
phi, second checker or fixed-point engine is introduced. Verified subtraction and
harness paths remain isolated. Ordinary mutation is checked/lowered, not executed
or proven; broader projection, mutation, invariants and destruction remain open.


## Referenced Copy-field access boundary (BED-024 / BD-039)

AST FieldAccess now retains the complete expression and a distinct field-token
span. Resolution preserves the canonical ParameterId/LocalId root plus written
field spelling/span. Existing expression typing classifies owned/shared/exclusive
roots from actual inferred types, selects the field in the canonical referent
record, and publishes CopyReferenceFieldRead { reference, record, field } with
exact Range result metadata. Owned CopyFieldRead remains a separate operation.

The existing HIR publication walker uses checked canonical tables for containing
function, exact reference-to-record root, reciprocal field membership and exact
range result, and rejects ordinary referenced reads in verified expressions.
MIR retains this typed leaf, checking Range result shape and every container;
it cannot establish HIR-table facts or loan validity without those tables/state.
No new pass, instruction, terminator, temporary or generalized place is introduced.

The bounded ownership sibling checks loop-handle condition protection, checked
reference type, availability and live lineage; it decrements finite use, invokes
ordinary expiry and returns no LoanId result. Thus copied arguments create no
receiving hold. The whole-record dereference helper still rejects Move referents.
Both finite/recurrent visitors explicitly count the reference handle. Shared and
exclusive permissions remain unchanged; holds and scoped recurrence retain loans
continuously through calls/backedges and false-exit normalization as before.

Loan.origin records only the canonical external ParameterId or first stored-borrow
LocalId (direct ephemeral borrows are unbound). Active identity remains exclusively
in Place → LoanId. Validation walks the current function's canonical initializer
lineage, checking borrow origin/owner/type/permission and same-loan alias/transfer
links. Exclusive source transfers are checked without requiring moved sources to
remain available. No second expected-LoanId map or field provenance is added.
Cloning, rollback assertions, semantic backedge comparisons and break integrity
include origin metadata. Branches retain only incoming provenance, as before.

Existing complete-expression rollback restores an earlier read's finite-use and
loan expiry after a distinct later child failure. BD-033/BD-034 enclosing boundaries
remain separate and unchanged; no leaf transaction or global hold-balancing rule
is added. Owned reads/assignment and verified/harness eligibility/proofs remain
unchanged. Broader projection, reference mutation, reborrowing and generalized
cyclic analysis remain unresolved; ordinary code is checked/lowered only.

## Exclusive referenced Copy-field assignment (BED-025 / BD-040)

The existing parser, AST and resolved FieldAssign retain the named root, field,
complete RHS and individual spans. Typing classifies the actual root type before
owned-local restrictions: exact mutable record references produce the distinct
CopyReferenceFieldAssign with Place/RecordId/FieldId, full TypedExpr and spans.
Shared and non-record references receive targeted Type diagnostics. HIR checks
canonical root/function membership, exact referent, reciprocal field/range tables,
nominal RHS type and every descendant. MIR preserves this operation and its RHS;
its structural validator has no canonical or loan tables.

The existing ownership checker adds a bounded operation transaction after
statement-list liveness and entry expiry. Read-only target authorization checks
loop eligibility, availability, exact reference type and existing live lineage.
It captures the original LoanId, consumes one finite target use without expiry,
and adds one hold to that loan before evaluating the entire RHS. Final read-only
authorization independently checks availability and canonical lineage resolving
to the same original LoanId. Only then is writing authorized; the operation
releases exactly its own hold and expires normally. No runtime field state is
modeled. Failure restores the complete prepared snapshot; success commits lawful
RHS transfers and temporary allocation. Nested calls release their own holds.

Both summary visitors include the target and every RHS occurrence. The immutable
initializer-index walker recognizes this non-declaration without adding an entry;
Rc metadata remains shared across snapshots. Existing join candidate validation,
semantic loop-edge checks and pre-discharge break gates remain intact. No second
loan map/checker, field identity in Place, projected authority, reborrow, coercion,
generalized dataflow, verifier/harness extension or CFG machinery is introduced.

## BED-026 bounded ordinary execution (BD-041)

`bounded` provides preparation limits and shared, non-refundable lineage counters.
Budget-aware lexer/parser/ownership entry points reuse existing semantic engines;
conservative preflight envelopes protect resolution, typing, checking, lowering,
and rejected representations. `mir::lower_with_origins` preserves block origins;
CFG reachability validation is iterative. `execution` owns the opaque immutable
successful-ownership artifact and exact HIR/MIR/origin correspondence validation.
Canonical FunctionId lookup accommodates verified/ordinary ID gaps. Private
runtime frames use monotonic IDs and canonical places; explicit continuations
execute only MIR flow. Storage growth, recursion, work, fuel, diagnostics, and
rendering are bounded. Typed values distinguish raw operands, ranges, records,
and references. There are no runtime loans, snapshots, or rollback. `main` routes
`run` to bounded reader preparation and execution independently of `verify_report`.
Private stopped-machine tests inspect prefix effects and unpublished destinations.
Retained verified-body operands receive the same bounded structural admission as
contracts before recursive validation and authority comparison, without proof
evaluation. Detached runtime payloads are reserved together with receiving buffer
growth. The private CLI reporting boundary preserves renderer host failures and
uses borrowed static emergency diagnostics without a second String allocation.
See `docs/BOUNDED_EXECUTION.md` for the full tool contract and host-failure boundary.

## BED-027 deterministic scope cleanup (BD-042)

BED-027 implements the frozen BD-042 architecture through a private synthetic
resource facility. Canonical typed representation distinguishes
Copy/Move, owner/reference, and resource-bearing/inert properties. A trusted
resource leaf carries canonical acquisition/release identity; recursive record
classification produces a bounded shared cleanup plan in reverse declaration
order. Ordinary Move values and references have no executable cleanup plan.

`hir::resources` uses canonical ResourceId/OperationId and FunctionId descriptors;
names never classify or dispatch resources. `Field` holds structural ValueType,
while source resolution continues to require named-range fields. Plans share
child RecordId references rather than expanding nested trees. Catalog validation
rejects cycles, foreign fields, unsupported pairings and noncanonical operation
bodies. A trusted acquire stub and owned release parameter cannot become arbitrary
callbacks.

`mir::cleanup` preserves lexical scope identity before structured HIR becomes flat
MIR control flow. Function cleanup Flow contains scopes, owner initialization
sites, exact exit sets, parameter order, protected-result metadata and origins.
Deterministic HIR/MIR/origin correspondence binds the complete artifact to opaque
approval. Dynamic scope activations separate
repeated loop iterations and retain successful-local-initialization order. Runtime
responsibility follows the actually executed ownership path and live/transferred
payload state, never the ownership checker's conservative `ConditionalMove` join
classification. Validated duplicate cleanup remains malformed even if a prior
operation would leave a slot vacant.

Return execution requires a protected result boundary: evaluate and transfer the
result, clean the callee's remaining scopes and parameters, retire the frame, then
deliver the result. Loop-body cleanup must precede header reevaluation and static
slot reuse. Pending construction must retain canonical FieldId membership and the
actual initialized field set; publication transfers those payloads into one whole
aggregate owner, while abort for future recoverable failure visits the initialized
set in reverse canonical declaration order. None of this creates source-visible
field ownership or rollback.

Cleanup operations and plans participate in opaque authority, HIR/MIR/origin
correspondence, admission limits, runtime storage accounting, and fuel. Configured
exhaustion or host release failure stops with prior release effects preserved and
cannot be reported as successful completion. A private constant-work synthetic
resource leaf and release-event trace are the first acceptable evidence mechanism;
they do not create public resource syntax or operating-system I/O.

`execution::machine::cleanup` owns the lazy private runtime state. Non-cloneable
Leaf/Aggregate payloads retain fresh acquisition identities through moves. Scope
histories provide order but own no duplicate payload. Transferred and Cleaned slot
states distinguish valid discharge from malformed vacancy. Protected outgoing,
detached, current-cleanup and work-list payloads remain accounted and retained on
terminal stops. Fixed trusted operations record Acquire/Attempt/Complete/Failure;
frame retirement is recorded only after successful cleanup. Release has no user
callback or operating-system handle.

PendingNext/PendingField continuations evaluate and commit fields in written
order. Exact initialized membership and full canonical field-set completion gate
publication. A private synthetic field-failure control aborts nested pending
containers inside-out through shared reverse-declaration plans, then stops the
tool. It neither rolls back moved sources nor unwinds ordinary scopes. Resource
temporaries are admitted only at existing local, return or pending-field boundaries;
unnamed resource call arguments reject. Public resource results reject before
acquisition. There is no new source failure system or resource syntax.

Admission bounds metadata, expression counts and type depth before recursive
authority checks and reserves the expanded frontend envelope. Runtime charges
scope operations, owner inspections, field traversal, construction and fixed
release. Prospective storage includes simultaneous detached payload and receiving
buffer growth. Lazy activation reserves State before publication. Resource-free
functions receive no cleanup Flow; an unused private catalog preserves the prior
fuel/storage path. Existing single ownership analysis, borrowing, replacement,
loop-carried Move restrictions and specialized verifier isolation remain unchanged.

Private malformed-artifact and conservation controls run through the canonical
approval boundary. The implementation ledger records milestone SHA/run evidence,
failures and repairs, predecessor identity reconciliation and final review status.

