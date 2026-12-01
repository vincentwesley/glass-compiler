// Glass OS: the hart's registers, as C.
#pragma once
#include "types.h"

#define csr_read(name) ({ uint v_; asm volatile("csrr %0, " #name : "=r"(v_)); v_; })
#define csr_write(name, v) asm volatile("csrw " #name ", %0" : : "r"(v))
#define csr_set(name, v) asm volatile("csrs " #name ", %0" : : "r"(v))
#define csr_clear(name, v) asm volatile("csrc " #name ", %0" : : "r"(v))

// sstatus
#define SSTATUS_SIE (1u << 1)  // interrupts on, in supervisor mode
#define SSTATUS_SPIE (1u << 5) // ...as they will be after sret
#define SSTATUS_SPP (1u << 8)  // the mode a trap came from: 1 supervisor, 0 user
#define SSTATUS_SUM (1u << 18)

// sie and sip
#define SIE_SSIE (1u << 1)
#define SIE_STIE (1u << 5) // timer
#define SIE_SEIE (1u << 9) // external: the UART

// scause
#define INTR (1u << 31)
#define CAUSE_ECALL_U 8

static inline void intr_on(void) { csr_set(sstatus, SSTATUS_SIE); }
static inline void intr_off(void) { csr_clear(sstatus, SSTATUS_SIE); }
static inline void sfence_vma(void) { asm volatile("sfence.vma zero, zero"); }

// Sv32 page tables: two levels of 1024 four-byte entries.
#define PGSIZE 4096
#define PGROUNDUP(a) (((a) + PGSIZE - 1) & ~(PGSIZE - 1))
#define PGROUNDDOWN(a) ((a) & ~(PGSIZE - 1))
#define PTE_V (1u << 0)
#define PTE_R (1u << 1)
#define PTE_W (1u << 2)
#define PTE_X (1u << 3)
#define PTE_U (1u << 4)
#define PTE_A (1u << 6)
#define PTE_D (1u << 7)
#define PA2PTE(pa) (((uint)(pa) >> 12) << 10)
#define PTE2PA(pte) (((pte) >> 10) << 12)
#define VPN(level, va) (((uint)(va) >> (12 + 10 * (level))) & 0x3FF)
#define SATP_SV32 (1u << 31)
#define MAKE_SATP(pt) (SATP_SV32 | ((uint)(pt) >> 12))
