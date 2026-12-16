# N1 interpreter observation bounds: preliminary source analysis

This is a static, unexecuted analysis for the private N1 test adapter. It is
not an acceptance result, a frozen semantic limit, or permission to relax an
exhaustion guard. The complete candidate and pinned Actions run must independently
check the assumptions below, every control path, actual high-water values,
representation sizes, observation work, comparison work and peak allocation.

The predecessor observation admission bounds are 1,048,576 records,
100,000,000 work units, 268,435,456 storage bytes and lineage 256. Comparison
admission separately bounds records and nodes at 1,048,576 each, work at
100,000,000 and storage at 268,435,456 bytes. Its existing defaults are 262,144
records, 65,536 nodes, 20,000,000 work and 67,108,864 bytes. These are
instrumentation bounds, not Bowfin fuel, logical storage or the 16,384-event
native carrier. A resource failure remains Incomplete.

## Conditional nominal `compute` record bound

The following is a candidate derivation to check against original MIR and the
actual ordinary `Machine` source; it must not be learned from an interpreter
trace or used to manufacture one.

* EV2 lists 1,675 reached operations, including 66 function Entries. Thus
  1,609 actual selected Drive/Eval tasks charge operation fuel.
* The selected continuations are 65 Invoke, 193 Commit, 129 Select, 66 Return,
  319 Binary and one Record: 773 tasks. The candidate selected-task total is
  `E = 1,609 + 773 = 2,382`.
* For a successful run with an empty final queue, every successful push is
  selected exactly once, so `P = E = 2,382`, including the root Drive push.
* Machine source has one Start, one Final and one Transition snapshot per
  selected task. Assuming each of EV2's 4,258 CUTs maps one-for-one to a real
  predecessor cut, `S = 1 + 4,258 + 2,382 + 1 = 6,642` snapshots. The
  one-for-one cut mapping must be independently checked for the full source
  schedule; the N1 event total alone is not a capture-record count.
* The fixed source has at most two simultaneous frames (F), three frame slots
  (L: root `state` and `next`, and step's parameter), and two operand values
  (V) at once. The latter follows only if the checked expression nesting,
  constructor arity and call/return evaluation order admit no additional held
  operand; this needs an independent path and failure-prefix check. A
  1,328-byte logical limit and the 136-byte Task capacity unit give Q<=9 queued
  tasks. These are simultaneous *length* bounds; capacity and actual allocator
  geometry require their own validation.

For the admitted resource-free slice, a snapshot has at most
`6 + 3F + 7L + 7V + 10Q` records. The constants count Cut/OriginKind/Inventory,
Accounting/Buffers/End, three rows per frame, up to seven rows for each
available two-field slot or operand, and at most eight task-descriptor rows
plus two N1 private-origin rows per queued task. The bounds above give <=137
records per snapshot. Each actually successful push has at most 12 extra rows
(two delimiters, two origin rows and up to eight task rows); each selection has
at most 11 (two origin rows, Executing and up to eight task rows). In this
closed ordinary slice one selected action calls `Machine::value` at most once,
so the pending/result pair adds at most `2E`. The one seed constructor adds
two builder rows; marker and complete State outcome add at most nine.

For the earlier queue/origin-only instrumentation, the conservative subtotal is:

`137*S + 12*P + 11*E + 2*E + 2 + 9 = 969,515`.

This subtotal is **not** a current fit claim: actual slot/value transition
markers have since been added and must also be counted.

The following preliminary source census covers those markers for the nominal
compute path. Each fixed transition group has three records. It needs an
independent operation-by-operation check against the final hooks, including
return delivery, record drain, parameter intake/truncation and field Copy.

| Actual post-success marker | Proposed count |
|---|---:|
| Slot creation | 2 |
| Scalar Copy / record Move | 192 / 1 |
| Whole-slot / field commit | 65 / 128 |
| Parameter intake / source truncation | 64 / 64 |
| Operand push / pop, including root delivery | 1,093 / 1,027 |
| Let reinitialization / frame retirement | 65 / 66 |
| Field Copy / record-field drain | 193 / 2 |
| **Total groups** | **2,962** |

If this census, all hook placement and the earlier snapshot/task bounds are
independently verified, it adds 8,886 rows and revises the nominal upper bound
to **978,401**, below the admitted 1,048,576 records but above the comparator's
262,144-record default. This arithmetic is not a measurement or an established
capture-fit proof. In particular it does not cover other roots, every control,
event-exhaustion, pinned Record size, work or peak storage. The coordinator
must derive each bound and select fixed admitted observation and comparison
limits before execution; no admitted ceiling may be enlarged after a failure.

One loose *candidate* upper bound for nominal capture work, conditional on the
same assumptions, is 8,991,530. For each snapshot, `5*137+1` covers one
`Capture::push` charge per possible snapshot record plus the source's
`4*delta+1` storage-traversal precharge. Add at most 20 for two frame inventory
and block searches over at most nine admitted blocks, 25 for five possible
slot/operand values including two-field scans, and `9*(1+2*23+2)=441` for
queued-task traversal and at most two expression lookups against 23 admitted
expression sites: at most 1,172 work per snapshot. Add the *entire* 978,401
record bound again as a deliberately double-counted allowance for pushes
outside snapshots, `48*(P+E)` for selected/pushed task expression and field
lookup work, 23 for initial expression indexing and 10 for outcome traversal:

`1,172*6,642 + 978,401 + 48*(2,382+2,382) + 23 + 10 = 8,991,530`.

This is below 10,000,000 only if the complete capture code and all constants
above are independently checked; it is not a comparator-work bound, a memory
bound, an exhaustion-control bound, or runtime evidence. Any additional
capture instrumentation or path requires recalculation before execution.

For a fixed-limit stop that is a true prefix of this same compute schedule,
at most nine actual tasks may remain queued. Therefore `E<=2,382`,
`P<=E+9`, `S<=6,642`, and the same conservative calculation gives at most
`969,623 + 8,886 = 978,509` records if its actual marker groups are a subset
of the independently verified nominal groups. This prefix argument does not cover a deliberately altered
branch, injected physical failure, changed plan, or other control with work
outside the lawful compute schedule.

The same source method gives smaller, preliminary nominal bounds for the other
lawful roots, subject to independent verification of task/cut correspondence:

| Root | Selected tasks E | Successful pushes P | Snapshots S | F, L, V, Q bounds | Record bound |
|---|---:|---:|---:|---|---:|
| `trap` | 22 | <=31 | 76 | 2, 2, 2, 9 | 10,544 plus transition groups |
| `short` | 5 | 5 | 21 | 1, 0, 1, 4 | 1,305 plus transition groups |
| `wide_trap` | 9 | <=16 | 35 | 2, 0, 2, 7 | 3,673 plus transition groups |

For `trap`, the 15 Drive/Eval tasks are accompanied by two Invoke, two Commit,
one selected Return, one Binary and one Record; the two Return continuations
above the trap remain unselected. Its 52 cuts imply `S=52+22+2=76` and the
terminal queue gives `P<=E+9`. For `short`, three Drive/Eval tasks plus
ShortCircuit and Return give E=5; its false result leaves no queued work.
For `wide_trap`, six Drive/Eval tasks plus Invoke, the callee Return and Binary
give E=9; the root Return is still queued when the Binary traps. The respective
logical-storage maxima yield the Q bounds. These are not predictions for the
deliberately unlawful short-circuit control: its RHS, extra depth and terminal
path require their own analysis. A result that does not establish a bound stays
unqualified rather than being covered by a hand-waved common envelope.

Record count alone does not establish memory or work fit. Capture pre-reserves
its record capacity and admits it only if
`records * schedule.observation[0] + schedule.observation[1] +
expressions * schedule.extraction[2] <= observation.storage`. The pinned
candidate must confirm those schedule sizes, including `size_of::<Record>()`,
against its required predecessor representation. Projection temporarily holds
the restored predecessor records, N1 indices and bounded queue in addition to
validator scratch. The N1-only predecessor projection also reserves slot and
operand shadow vectors at `min(number_of_transition_groups, comparison.nodes)`;
their actual capacities times pinned element sizes count toward peak storage,
and scans and image lookahead consume the same work allowance. Subsequent
engine-local replay and the normalized fact
arena share one invocation's independently claimed work and storage budget;
each peer has a separate claim and comparison has another budget. The exact
per-phase peak and cumulative work must be derived from source and checked
against the already admitted bounds before qualification.

The 15,271 native event envelope, 1,113-event slack, 16-slot budget and all
semantic neighbors are unchanged. The deliberate event-exhaustion control
must remain Inconclusive and may not be turned into a larger carrier or a
semantic comparison.
