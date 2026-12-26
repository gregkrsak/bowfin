# Bowfin Release Checklist

This checklist defines the canonical version and codename sources of truth and
the deterministic end-to-end release sequence across `gregkrsak/bowfin` and
`gregkrsak/bowfin-web`.

## 1. Canonical sources of truth

Bowfin derives release identity from two canonical declarations in
`gregkrsak/bowfin`:

- **Semantic version (`X.Y.Z`)**: `version = "X.Y.Z"` under `[package]` in
  `compiler/Cargo.toml` (surfaced at compile time via `env!("CARGO_PKG_VERSION")`).
- **Release codename**: `pub const RELEASE_CODENAME: &str = "<Codename>";` at
  the crate root of `compiler/lib.rs` (kept on a single top-level line).

The following consumers derive the version and codename automatically and
require **no manual edits** during a release bump:

- `compiler/main.rs` (`--version`, `-V`, no-arguments welcome screen, `--help`,
  and `--help-profiles`)
- `compiler/tests/toolchain_identity.rs` (CLI identity, welcome, help,
  authority-account header, and strict `MAJOR.MINOR.PATCH` / ASCII alphabetic
  codename format checks)
- `compiler/tests/source_extension.rs` (corpus `bowfin audit` authority-account
  header checks)
- `.github/workflows/verify.yml` and `.github/workflows/release.yml` (parsed
  directly from `compiler/Cargo.toml` and `compiler/lib.rs`)

## 2. Touchpoints in `gregkrsak/bowfin`

Every version or codename bump edits only these intentional files in
`gregkrsak/bowfin`:

1. **`compiler/Cargo.toml`**: Update `version = "X.Y.Z"`.
2. **`Cargo.lock`**: Sync the `bowfin-compiler` package entry to
   `version = "X.Y.Z"` (for example via `cargo check -j 2`).
3. **`compiler/lib.rs`**: Update
   `pub const RELEASE_CODENAME: &str = "<Codename>";` when the release changes
   codename (preserve the exact single-line top-level declaration format).
4. **`compiler/README.md`**: Update the expected `bowfin --version` example
   output block (`Bowfin vX.Y.Z (<Codename>)`) in the quickstart guide.
5. **Pinned audit and cryptographic candidate-binding fixtures (3 files)**:
   Keep these explicitly pinned rather than dynamic—they prove that
   `bowfin-compiler/<version>` is folded into sealed audit authority records
   and Stage N1 canonical candidate-binding SHA-256 digests:
   - `compiler/execution/audit/migration_tests.rs`: Update the current side of
     `Field::Compiler` in `MAPPINGS` and `CURRENT_HEADER` to
     `bowfin-compiler/X.Y.Z` (leaving historical `klyxr-compiler/0.0.1`
     unchanged and keeping `NEIGHBORS` entries distinct from the new version).
   - `compiler/execution/native/plan.rs`: Update the 64-character hex
     `candidate` SHA-256 digest in
     `compute_joined_timeline_reconciles_original_payloads_and_all_stops`. Run:
     ```sh
     cargo test -j 2 --locked --package bowfin-compiler --lib \
       compute_joined_timeline_reconciles_original_payloads_and_all_stops -- --nocapture
     ```
     to inspect the recomputed `candidate binding <hex>` value.
   - `compiler/execution/native/compute_candidate_binding.rs`: Update
     `PRIOR_BINDING: [u8; 32]` in
     `compute_candidate_association_streams_with_exact_budget_and_disposal` to
     the 32-byte array matching that exact `candidate` SHA-256 digest.

## 3. Touchpoints in `gregkrsak/bowfin-web`

Update `gregkrsak/bowfin-web` **only after** the `vX.Y.Z` GitHub Release
archives and `SHA256SUMS.txt` are published live on `gregkrsak/bowfin`:

1. **`install.sh`** (Unix POSIX `sh` installer for macOS and Linux): Update
   `BOWFIN_VERSION="X.Y.Z"`, the header version/codename comment, and the
   plain-text `print_usage` lines (zero Markdown backticks in comments or
   terminal output).
2. **`install.ps1`** (Windows PowerShell 5.1+ and 7 installer): Update
   `$BowfinVersion = 'X.Y.Z'` and the header version/codename comment (zero
   Markdown backticks in comments or terminal output).
3. **`index.html`**: Update the navbar version badge, hero experimental version
   pill, status snapshot version label, quickstart version copy, expected
   `Bowfin vX.Y.Z (<Codename>)` `--version` check,
   `releases/download/vX.Y.Z/SHA256SUMS.txt` and `releases/tag/vX.Y.Z` links,
   and the keyword equivalence table version label and caption.
4. **`app.js`**: Update `OS_GUIDES` (`macos`, `windows`, `linux`) headings,
   plain-English descriptions, and prerequisite notes, the
   `FIRST_VERIFY_PASS_STDOUT` version comment, the copy-button toast string, and
   the `BD014` canonical/alias captions (zero Markdown backticks in code
   comments).

## 4. Deterministic release sequence (`dev -> staging -> prod -> tag -> bowfin-web`)

Never open a feature or release-preparation pull request directly against
`prod` on either repository. Follow this exact sequence:

1. **Prepare release branch (`dev` off `staging` in `gregkrsak/bowfin`)**:
   Confirm `staging` is synchronized with `prod` (fast-forwarding `staging` to
   `prod` first if behind), branch off `staging` (for example
   `chore/release-vX.Y.Z`), apply the `gregkrsak/bowfin` touchpoints in
   Section 2, and run full local verification (`cargo fmt --all -- --check`,
   `cargo clippy --locked --workspace --all-targets -j 2 -- -D warnings`,
   `cargo test -j 2 --locked`, and `scripts/verify-*.py`) with zero failures
   and zero Markdown backticks (`0x60`) in Rust source, comments, diagnostics,
   or CLI output.
2. **Merge to `staging` (`dev -> staging`)**: Open a PR targeting `staging`.
   Require all GitHub Actions checks green plus independent pre-staging
   adversarial review by Sarah posted as a public comment on the PR with zero
   open findings before merging into `staging`.
3. **Promote to `prod` (`staging -> prod`)**: Open the promotion PR from
   `staging` targeting `prod` (unmilestoned). Require all GitHub Actions checks
   green plus independent pre-prod adversarial review by Sarah posted as a
   public comment on the PR with zero open findings before merging into `prod`.
4. **Tag `prod` and publish release assets (`tag`)**: Create and push tag
   `vX.Y.Z` on the merged `prod` commit. Verify that `.github/workflows/release.yml`
   succeeds across all three targets (`x86_64-unknown-linux-musl`,
   `aarch64-apple-darwin`, and static-CRT `x86_64-pc-windows-msvc` with zero
   dynamic `VCRUNTIME` or `MSVCP` DLL imports), validates `SHA256SUMS.txt`, and
   publishes the `Bowfin vX.Y.Z (<Codename>)` GitHub Pre-release. Confirm all
   three archives and `SHA256SUMS.txt` download cleanly before updating the
   website.
5. **Roll out website and installers (`bowfin-web` via `dev -> staging -> prod`)**:
   Branch off `staging` in `gregkrsak/bowfin-web`, update the four files in
   Section 3, pass Sarah's pre-staging adversarial review (with public PR
   comment and zero open findings) into `staging`, then pass Sarah's pre-prod
   adversarial review (with public PR comment and zero open findings) from
   `staging` into `prod`. Verify live `https://bowfin-lang.com/`, `install.sh`,
   and `install.ps1` end to end against the published `vX.Y.Z` release assets.
