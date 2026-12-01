# Glass Kernel

**The machine an operating system runs on, made to be looked through.** A
RISC-V computer written from scratch in Rust (no dependencies) and compiled to
WebAssembly: one processor core (a "hart") with RAM, a timer and a serial port.
Watch a program move between machine, supervisor and user mode, see every trap
arrive with the reason, and follow any address through the page tables to its
physical home. A small teaching kernel, with processes, system calls and a file
system, is the next part (docs/PLAN.md M6b).

**Try it:** https://vincentwesley.github.io/glass-compiler/kernel/

![Glass Kernel: the paging program, paused in the supervisor's trap handler after a page fault](../../docs/screenshots/kernel-desktop-dark.png)

## Graded by riscv-tests

The official [riscv-tests](https://github.com/riscv-software-src/riscv-tests)
are a pinned submodule at `packages/kernel/riscv-tests`. `scripts/grade.mjs`
assembles every RV32 test with clang, links it with the suite's own
environment, and runs it headless; a test passes when it writes 1 to `tohost`.

**141 of 141 graded tests pass**:

| Suite | What it checks | Passed |
| --- | --- | --- |
| rv32ui-p, rv32ui-v | base integer instructions, in machine mode and again in user mode under Sv32 paging | 42 + 42 |
| rv32um-p, rv32um-v | multiply and divide | 8 + 8 |
| rv32ua-p, rv32ua-v | atomics: LR/SC and the AMOs | 10 + 10 |
| rv32mi-p | machine mode: CSRs, traps, illegal and misaligned, counters | 15 |
| rv32si-p | supervisor mode: CSRs, delegation, system calls, accessed and dirty bits, WFI | 6 |

Skipped, with the reason: `rv32mi-p-pmpaddr` (physical memory protection is not
built).

## The machine

- RV32IMA with Zicsr and Zifencei; machine, supervisor and user mode; trap
  delegation; Sv32 paging with hardware-set accessed and dirty bits.
- A board shaped like QEMU's `virt`: RAM at 0x8000_0000 (1 MiB on the page),
  the CLINT timer at 0x0200_0000, a UART at 0x1000_0000 and a power switch at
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

The two demo programs are in `programs/`, in commented assembly: `traps.S`
(machine mode, user mode and every way between them) and `paging.S` (a tiny
supervisor that maps pages on demand).

Design notes: [docs/DECISIONS.md](../../docs/DECISIONS.md) S26 and S27.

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
node scripts/record-results.mjs kernel   # re-record results.json
```

The CLI runs any program headless:
`cargo run --release -p glass-kernel -- run program.elf` prints the result and
the UART output as JSON. Set `GLASS_KERNEL_TRACE=1` to print every trap.

## Licence and credits

MIT, copyright (c) 2026 Vin's Atelier (Vincent Wesley). Designed and built by
Vin, Vin's Atelier. riscv-tests (BSD-3-Clause, the Regents of the University of
California) is used at test time only, never shipped (see
[THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md)). The logo (by
@portus_workstation / @wason25_pz) and the credits-card art are all rights
reserved; see [NOTICE.md](../../NOTICE.md). Provided as is, no warranty.
