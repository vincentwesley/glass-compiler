# Glass Kernel

**An operating system you can see through.** A RISC-V computer written from
scratch in Rust (no dependencies) and compiled to WebAssembly: one processor
core (a "hart") with RAM, a timer, a serial port and a disk. On it runs
**Glass OS**, a small Unix-like kernel in C in the spirit of xv6: processes, a
scheduler, a page table per process, system calls, a file system and a shell.
Watch a program move between machine, supervisor and user mode, see every trap
arrive with the reason, follow any address through the page tables to its
physical home, and read the kernel's process table straight out of RAM.

Pane and C programs from the other Glass pages run inside it as WebAssembly,
on Glass Wasm's interpreter compiled for RISC-V: source → WebAssembly → Glass
Wasm → Glass OS → this machine → your browser.

**Try it:** https://vincentwesley.github.io/glass-compiler/kernel/

![Glass Kernel: the paging program, paused in the supervisor's trap handler after a page fault](../../docs/screenshots/kernel-desktop-dark.png)

## Graded by riscv-tests

The official [riscv-tests](https://github.com/riscv-software-src/riscv-tests)
are a pinned submodule at `packages/kernel/riscv-tests`. `scripts/grade.mjs`
assembles every RV32 test with clang, links it with the suite's own
environment, and runs it headless; a test passes when it writes 1 to `tohost`.

**141 of 141 graded tests pass** (and Glass OS has its own known answers,
below):

| Suite | What it checks | Passed |
| --- | --- | --- |
| rv32ui-p, rv32ui-v | base integer instructions, in machine mode and again in user mode under Sv32 paging | 42 + 42 |
| rv32um-p, rv32um-v | multiply and divide | 8 + 8 |
| rv32ua-p, rv32ua-v | atomics: LR/SC and the AMOs | 10 + 10 |
| rv32mi-p | machine mode: CSRs, traps, illegal and misaligned, counters | 15 |
| rv32si-p | supervisor mode: CSRs, delegation, system calls, accessed and dirty bits, WFI | 6 |

Skipped, with the reason: `rv32mi-p-pmpaddr` (physical memory protection is not
built).

## Glass OS

The kernel is in [`os/kernel`](os/kernel), the programs in [`os/user`](os/user)
and the WebAssembly runner in [`os/wasm`](os/wasm).

- Boot in machine mode, a small SBI-like shim for the timer, the kernel in
  supervisor mode with interrupts and exceptions delegated to it.
- Processes with `fork`, `exec`, `exit`, `wait`, `kill`; a round-robin
  scheduler on the timer; `sleep` and `uptime`.
- A page table per process (Sv32): code read-only and executable, data
  without execute, a guard page under the stack, the heap grown by `sbrk`.
- Files: `open`, `read`, `write`, `close`, `dup`, `fstat`, `unlink`, on a
  file system on the disk (4 KiB blocks, one directory, inodes with direct and
  indirect blocks), and `pipe`.
- A shell with `<`, `>`, `|` and `&`; Control-C and Control-D. Programs: `ls`,
  `cat`, `echo`, `wc`, `rm`, `ps`, `kill`, `sleep`, `strace`, `halt`,
  `systest` and `wasm`.
- `wasm` is Glass Wasm's VM (`packages/wasm/crate` without its `std`
  feature) compiled for `riscv32im-unknown-none-elf`. The shell runs
  `name.wasm` for `name`, so `fizzbuzz` runs the Pane example.

**Known answers:** `systest` checks every system call (46 checks, all pass),
and every Pane and C example prints exactly what its own page says. Booted
headless by `cargo test -p glass-kernel --test os`, as a person would type.

## The machine

- RV32IMA with Zicsr and Zifencei; machine, supervisor and user mode; trap
  delegation; Sv32 paging with hardware-set accessed and dirty bits.
- A board shaped like QEMU's `virt`: RAM at 0x8000_0000 (1 MiB for a bare
  program, 16 MiB for Glass OS), the CLINT timer at 0x0200_0000, a UART at
  0x1000_0000, a disk controller at 0x1000_1000 and a power switch at
  0x0010_0000.
- Deterministic: stepping back restores a snapshot and replays.

## On the page

- Run at 60 steps a second or flat out, step, and step back.
- The code around the program counter, fetched through the page table, with the
  program's labels and breakpoints.
- All 32 registers by their ABI names, the privilege mode, mstatus field by
  field, and the machine and supervisor trap registers.
- Every trap: its cause, the mode it came from and went to, and a button that
  goes back to just after it.
- A page-table walker: any virtual address split into VPN[1], VPN[0] and offset,
  followed through each table to its physical address, or to the reason it
  faults.
- Memory, virtual or physical. Open any 32-bit RISC-V ELF file of your own; it
  never leaves your browser.
- With Glass OS: type at the console; the process table and each process's
  address space, decoded from RAM; the files, read off the disk; and "Follow a
  program", from its source to a running process.

The two demo programs are in `programs/`, in commented assembly: `traps.S`
(machine mode, user mode and every way between them) and `paging.S` (a tiny
supervisor that maps pages on demand).

Design notes: [docs/DECISIONS.md](../../docs/DECISIONS.md) S26 to S30.

## Running it yourself

From the repository root, with Rust (pinned in `rust-toolchain.toml`), Node 24,
and clang and lld for the tests:

```sh
git submodule update --init --recursive --depth 1 packages/kernel/riscv-tests
cargo test -p glass-kernel               # unit tests and the demo programs' known answers
npm run grade -w @glass/kernel           # riscv-tests
npm run dev -w @glass/kernel             # the page at http://localhost:5173/glass-compiler/kernel/
npm run test:e2e -w @glass/kernel        # Playwright + axe on the built site
npm run programs -w @glass/kernel        # reassemble the demo programs
rustup target add riscv32im-unknown-none-elf
node packages/kernel/scripts/build-os.mjs   # rebuild Glass OS into public/os/
cargo run --release -p glass-kernel -- os packages/kernel/public/os/kernel.elf packages/kernel/public/os/disk.img ls fizzbuzz
node scripts/record-results.mjs kernel   # re-record results.json
```

The CLI runs any program headless:
`cargo run --release -p glass-kernel -- run program.elf` prints the result and
the UART output as JSON. Set `GLASS_KERNEL_TRACE=1` to print every trap.

## Licence and credits

MIT, copyright (c) 2026 Vin's Atelier (Vincent Wesley). Designed and built by
Vin, Vin's Atelier. riscv-tests (BSD-3-Clause, the Regents of the University of
California) is used at test time only, never shipped. Glass OS follows MIT's
xv6 (MIT licence; its notice is in [`os/LICENSE-xv6`](os/LICENSE-xv6)). See
[THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md). The logo (by
@portus_workstation / @wason25_pz) and the credits-card art are all rights
reserved; see [NOTICE.md](../../NOTICE.md). Provided as is, no warranty.
