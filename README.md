# Bowfin cybersecurity evidence

This branch is a publication and transport surface for immutable Bowfin
cybersecurity evidence. It is not an implementation, integration, or release
branch. Publication here grants no source acceptance, checkpoint acceptance,
continuation, pull-request, merge, native-admission, or project authority.

The BED-038 `trap` T2 Wave 1 chain is published without gaps:

| Checkpoint | Candidate | Producer environment | Recorded disposition |
| --- | --- | --- | --- |
| Wave 1A | `481962d24e1548aa964cc168419a8bf14ac77021` | Arnold, pre-Hinoki | Owner accepted |
| Wave 1B | `ade59fcb1d823887373ea23b90c45033ec284183` | Arnold through Hinoki | Owner accepted |
| Wave 1C | `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b` | Arnold through Hinoki | Engineering complete; independent review pending |

Large ZIPs are stored as deterministic 8 MiB Git parts because the publishing
interface has a 16 MiB request envelope. The parts are transport only. Their
`PUBLICATION.json` records the canonical artifact name, byte count, SHA-256,
ordered parts, candidate identity, provenance, and disposition.

Verify and reconstruct one checkpoint with:

```sh
python3 verify_wave.py BED-038/trap-T2/Wave-1C --output-dir recovered
```

The verifier authenticates every part and standalone file, reconstructs each
canonical artifact, checks its byte count and SHA-256, and tests ZIP integrity.
Always fetch or clone an exact evidence commit for review; do not rely only on a
mutable branch name.

These files were backfilled after Greg Krsak established GitHub-first evidence
transport. The publication dates are not represented as the original execution
dates, and no historical package bytes were regenerated or rewritten.
