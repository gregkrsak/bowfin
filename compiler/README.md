# Installing & Running Bowfin (First-Time Guide)

Welcome! This guide walks you through installing the `bowfin` command on your computer and running your first Bowfin program—even if you have never written a program or used a terminal before.

- **Time needed:** About 5 minutes (mostly waiting for a one-time download).
- **No prior experience needed:** Bowfin's prototype is currently built from source using a tool called Rust, but **you do not need to know Rust** (or any other language) to install or use Bowfin.

---

## Before you start: Open your terminal

You will copy and paste a few short commands into your computer's **terminal** (a text window where you type commands and press **Enter**):

- **macOS:** Press `Cmd + Space`, type **Terminal**, and press **Enter**.
- **Windows:** Press the **Windows** key, type **PowerShell** (or **Terminal**), and press **Enter**.
- **Linux:** Press `Ctrl + Alt + T`, or open **Terminal** from your apps menu.

---

## Step 1: Install Git (downloads Bowfin onto your computer)

Choose your operating system, paste the command into your terminal, and press **Enter**:

- **macOS:**
  ```sh
  xcode-select --install
  ```
  *(A popup will appear asking to install Command Line Developer Tools—click **Install** and wait for it to finish. If it says they are already installed, you're all set!)*

- **Windows (PowerShell):**
  ```powershell
  winget install --id Git.Git -e --source winget
  ```
  *(When it finishes, close PowerShell and open a fresh PowerShell window.)*

- **Linux (Ubuntu / Debian):**
  ```sh
  sudo apt update && sudo apt install -y git curl build-essential
  ```
  *(Type your computer login password if asked—nothing will show on screen while you type, which is normal—then press **Enter**.)*

- **Linux (Fedora):**
  ```sh
  sudo dnf install -y git curl gcc
  ```

**Check that Step 1 worked:**
```sh
git --version
```
You should see a version number like `git version 2.x.x`.

---

## Step 2: Install Rust (the one-time tool that builds `bowfin`)

Bowfin uses Rust's official installer (`rustup`), which automatically downloads the exact version Bowfin needs (`1.80.0`):

- **macOS and Linux:**
  ```sh
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
  ```
  When it asks how to proceed, press **Enter** to pick the default option (`1`). When it finishes, **close your terminal and open a new one** (or run `source "$HOME/.cargo/env"`).

- **Windows (PowerShell):**
  ```powershell
  winget install --id Rustlang.Rustup -e --source winget
  ```
  When it finishes, **close PowerShell and open a new PowerShell window**.
  *(If Windows asks for C++ build tools or shows `linker 'link.exe' not found`, install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) and check **"Desktop development with C++"**.)*

**Check that Step 2 worked:**
```sh
cargo --version
```
You should see a version number like `cargo 1.x.x`.

---

## Step 3: Download and install Bowfin

Now download Bowfin and build the `bowfin` command (this works on macOS, Windows, and Linux):

```sh
git clone https://github.com/gregkrsak/bowfin.git
cd bowfin
cargo install --locked --path compiler --bin bowfin
```

> **What's happening here?** The first time you run `cargo install`, Rust automatically downloads the pinned `1.80.0` toolchain and builds the `bowfin` program for your computer. Expect this to take **1–3 minutes**. You only need to do it once.

**Check that Step 3 worked:**
```sh
bowfin --version
```
You should see:
```text
Bowfin v0.0.3 (Darter)
```

> **Seeing `command not found` after restarting your terminal?**
> - **Linux (including Ubuntu):** Run this once, then try `bowfin --version` again:
>   ```sh
>   echo 'export PATH="$HOME/.cargo/bin:$PATH"' >> ~/.bashrc && source ~/.bashrc
>   ```
> - **macOS:** Run `echo 'export PATH="$HOME/.cargo/bin:$PATH"' >> ~/.zshrc && source ~/.zshrc` once, then try again.
> - **Windows:** Close PowerShell and open a brand-new window so it loads `%USERPROFILE%\.cargo\bin`.
> - *(Built locally instead of installing globally? Run `./target/release/bowfin --version` from the `bowfin` folder.)*

<details>
<summary>Optional: Build or run Bowfin without installing it globally</summary>

```sh
# Build a local copy at ./target/release/bowfin
cargo build --locked --release --bin bowfin
./target/release/bowfin --version

# Or run directly through Cargo from inside the bowfin folder
cargo run --locked --bin bowfin -- verify examples/battery_ok.bow
```

</details>

<details>
<summary>Troubleshooting: Build failed with a Rust version error on Ubuntu/Debian</summary>

Your computer may already have an older system copy of Rust installed. Run `sudo apt remove cargo rustc`, then re-run Step 2 and Step 3.

</details>

---

## Step 4: Run your first Bowfin programs

Make sure you are still inside the `bowfin` folder (`cd bowfin`), then try these three commands:

### 1. Prove a program's safety rules before running it

```sh
bowfin verify examples/battery_ok.bow
```
Bowfin reads `examples/battery_ok.bow` and mathematically proves its battery charge can never drop below `0%`—before a single line of code ever executes.

### 2. Watch Bowfin catch a bug before it happens

```sh
bowfin verify examples/battery_fail.bow
```
This file intentionally tries to drain a battery past empty. Bowfin refuses it and points you to the exact line and reason.

### 3. Run a Bowfin program

```sh
bowfin run examples/ordinary_run.bow --function demo
```
This runs the `demo` function using Bowfin's built-in cross-platform runner (works identically on macOS, Windows, and Linux).

### 4. Try the trusted sensor demo (optional)

```sh
bowfin run examples/trusted_sensor.bow --function sample --profile sensor-demo
bowfin audit examples/trusted_sensor.bow --function sample --profile sensor-demo
```
*(Want the full **Sentinel 0** sensor-monitoring reference application? See [docs/SENTINEL.md](../docs/SENTINEL.md) for its `examples/sentinel.bow` walkthrough and commands.)*

---

## Step 5 (Optional): Compile standalone native binaries (64-bit Linux & Windows x86-64)

Everything in Steps 1–4 works on macOS, Windows, and Linux. You can also inspect the Restricted C17 or LLVM IR code Bowfin generates on **any** operating system with no extra tools installed (pass `--target x86_64-unknown-linux-gnu` or `--target x86_64-pc-windows-gnu` to select either supported target offline):

```sh
# Generate readable Restricted C17 code
bowfin build examples/ordinary_run.bow --function demo --experimental-native --emit-c -o ordinary_demo.c

# Generate LLVM IR
bowfin build examples/ordinary_run.bow --function demo --experimental-native --emit-llvm -o ordinary_demo.ll
```

If you are running directly on **64-bit Linux (`x86_64`)** or **64-bit Windows (`x86_64`)**, you can compile an admitted ordinary or `--profile sensor-demo` Bowfin function all the way into a standalone native executable for that same host operating system (cross-compiling linked binaries across operating systems or for other CPU architectures is not supported):

### On 64-bit Linux (`x86_64`)

1. **Install the optional native tools (Ubuntu / Debian):**
   ```sh
   sudo apt update && sudo apt install -y gcc llvm-18
   ```
   *(Bowfin requires authentic GNU `gcc`—generic `cc` aliases or Clang wrappers are rejected—and `llc-18` for the Direct LLVM backend. Override paths with `--gcc <path>` / `BOWFIN_GCC` and `--llc <path>` / `BOWFIN_LLC`.)*

2. **Compile and run:**
   ```sh
   # Direct LLVM backend (uses llc-18 + GNU gcc)
   bowfin build examples/ordinary_run.bow \
     --function demo --experimental-native --backend llvm -o /tmp/ordinary_demo
   /tmp/ordinary_demo

   # Restricted C17 backend (uses GNU gcc)
   bowfin build examples/ordinary_run.bow \
     --function demo --experimental-native --backend c -o /tmp/ordinary_demo_c
   /tmp/ordinary_demo_c
   ```

### On 64-bit Windows (`x86_64`, PowerShell)

1. **Install the optional native tools (MinGW-w64 UCRT GCC + LLVM `llc`):**
   ```powershell
   winget install --id MSYS2.MSYS2 -e --source winget
   C:\msys64\usr\bin\pacman.exe -S --noconfirm mingw-w64-ucrt-x86_64-gcc
   rustup component add llvm-tools-preview --toolchain 1.80.0-x86_64-pc-windows-msvc
   ```
   *(Bowfin requires authentic 64-bit MinGW-w64 GNU `gcc.exe`, such as MSYS2 UCRT64 at `C:\msys64\ucrt64\bin\gcc.exe`—Clang or MSVC `cl.exe` wrappers are rejected—plus LLVM 18 `llc.exe` for `--backend llvm`, discovered automatically from `llvm-tools-preview` or `PATH`. Override paths if needed with `--gcc <path>` / `BOWFIN_GCC` and `--llc <path>` / `BOWFIN_LLC`.)*

2. **Compile and run:**
   ```powershell
   # Direct LLVM backend (uses LLVM 18 llc + MinGW-w64 UCRT gcc)
   bowfin build examples/ordinary_run.bow --function demo --experimental-native --backend llvm -o .\ordinary_demo.exe
   .\ordinary_demo.exe

   # Restricted C17 backend (uses MinGW-w64 UCRT gcc)
   bowfin build examples/ordinary_run.bow --function demo --experimental-native --backend c -o .\ordinary_demo_c.exe
   .\ordinary_demo_c.exe
   ```

---

## Quick Command Reference

| Command | Plain-English summary |
|---|---|
| `bowfin verify [--require-proof] <file.bow>` | Checks your code and proves supported math contracts (`requires`/`ensures`); pass `--require-proof` to exit non-zero if zero `verified` function bodies were proven |
| `bowfin check <file.bow>` | Checks syntax, types, ownership, borrowing, and effects (same current pass as `verify`) |
| `bowfin run <file.bow> --function <name>` | Runs a function in the safe, cross-platform interpreter ([details](../docs/BOUNDED_EXECUTION.md)) |
| `bowfin audit <file.bow> --function <name> --profile sensor-demo` | Audits resource handling and limits under the `sensor-demo` profile |
| `bowfin build <file.bow> --function <name> --experimental-native (--backend <llvm\|c> \| --emit-llvm \| --emit-c) [--target <triple>] [-o <path>] [--profile sensor-demo ...]` | Compiles an admitted ordinary or `sensor-demo` function to a host-matched 64-bit Linux or 64-bit Windows (`x86_64`) executable, or writes offline LLVM IR / Restricted C17 for `x86_64-unknown-linux-gnu` or `x86_64-pc-windows-gnu` |
| `bowfin` | Prints the Bowfin welcome screen and quick command overview |
| `bowfin --help` / `-h` / `help` | Prints the complete CLI reference (commands, options, budget ceilings, and exit codes) |
| `bowfin --version` / `-V` | Prints the installed Bowfin version and release codename |

- **Exit codes:** `0` = success, `1` = code/proof/runtime/lint failure, `2` = command usage, missing toolchain, or file error.
- **Comment reminder:** By default, Bowfin prints a gentle warning if a nonempty `.bow` file has no `//` comments. Override with `--allow commentless-source`, `--warn commentless-source`, or `--deny commentless-source`.
- **Opening `.bow` files:** Another app called VirtualBow also uses `.bow`. Run `bowfin` from your terminal or open `.bow` files directly from your text editor rather than double-clicking them. (`bowfin` is the sole CLI binary and `.bow` is the sole accepted source file extension; legacy `.klx` and other non-`.bow` paths are rejected with exit code `2`.)

---

## For Contributors: Running the Test Suite

Contributors and automated agents must follow the active Rust `1.80.0` host-compiler safety rules in [docs/ai/TOOLCHAIN_CONSTRAINTS.md](../docs/ai/TOOLCHAIN_CONSTRAINTS.md). From the repository root:

```sh
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
```

---

## Want to learn more about the compiler?

Ready to look under the hood? Read the **[Compiler Engineering Reference](REFERENCE.md)** for the full supported grammar, ownership and borrowing rules, verification scope, and historical design-decision progression (`BED-003` through `BED-037`).
