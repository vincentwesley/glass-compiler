// Glass OS: the small types every file uses.
#pragma once

typedef unsigned char uchar;
typedef unsigned short ushort;
typedef unsigned int uint;
typedef unsigned long long uint64;
typedef uint pte_t;
typedef uint *pagetable_t; // the physical address of a root page table

#define NULL ((void *)0)
