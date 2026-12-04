// Built-in WebAssembly modules for the debugger. Each one runs an export with
// default arguments; `expect` is checked by the unit tests (a known answer).

export interface Example {
  id: string;
  title: string;
  blurb: string;
  source: string;
  run: { export: string; args: string[] };
  expect: { results?: string[]; trap?: string; output?: string[]; memory?: { at: number; text: string } };
}

export const EXAMPLES: Example[] = [
  {
    id: 'factorial',
    title: 'Factorial',
    blurb: 'Recursion: every call pushes a new frame with its own $n. Watch the frames stack up, then unwind.',
    source: `(module
  ;; n! computed recursively, with 64-bit integers
  (func $fac (export "fac") (param $n i64) (result i64)
    (if (result i64) (i64.eqz (local.get $n))
      (then (i64.const 1))
      (else
        (i64.mul
          (local.get $n)
          (call $fac (i64.sub (local.get $n) (i64.const 1))))))))
`,
    run: { export: 'fac', args: ['5'] },
    expect: { results: ['120'] },
  },
  {
    id: 'loop',
    title: 'Sum with a loop',
    blurb: 'A block and a loop: br_if leaves the block when the count reaches zero, br jumps back to the top of the loop.',
    source: `(module
  ;; 1 + 2 + ... + n
  (func (export "sum") (param $n i32) (result i32)
    (local $total i32)
    (block $done
      (loop $again
        (br_if $done (i32.eqz (local.get $n)))
        (local.set $total (i32.add (local.get $total) (local.get $n)))
        (local.set $n (i32.sub (local.get $n) (i32.const 1)))
        (br $again)))
    (local.get $total)))
`,
    run: { export: 'sum', args: ['10'] },
    expect: { results: ['55'] },
  },
  {
    id: 'memory',
    title: 'Reverse a word in memory',
    blurb: 'Linear memory: a data segment puts "glass" at address 16, then loads and stores swap the bytes in place.',
    source: `(module
  (memory (export "memory") 1)
  (data (i32.const 16) "glass")
  ;; Reverses len bytes starting at start, in place.
  (func (export "reverse") (param $start i32) (param $len i32)
    (local $end i32)
    (local $tmp i32)
    (local.set $end (i32.sub (i32.add (local.get $start) (local.get $len)) (i32.const 1)))
    (block $done
      (loop $swap
        (br_if $done (i32.ge_u (local.get $start) (local.get $end)))
        (local.set $tmp (i32.load8_u (local.get $start)))
        (i32.store8 (local.get $start) (i32.load8_u (local.get $end)))
        (i32.store8 (local.get $end) (local.get $tmp))
        (local.set $start (i32.add (local.get $start) (i32.const 1)))
        (local.set $end (i32.sub (local.get $end) (i32.const 1)))
        (br $swap)))))
`,
    run: { export: 'reverse', args: ['16', '5'] },
    expect: { results: [], memory: { at: 16, text: 'ssalg' } },
  },
  {
    id: 'print',
    title: 'Print squares',
    blurb: 'Calling the host: print_i32 is imported from "spectest", the host module every spec test can use. Its lines appear in Output.',
    source: `(module
  (import "spectest" "print_i32" (func $print (param i32)))
  (func (export "squares") (param $n i32)
    (local $i i32)
    (loop $next
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (call $print (i32.mul (local.get $i) (local.get $i)))
      (br_if $next (i32.lt_u (local.get $i) (local.get $n))))))
`,
    run: { export: 'squares', args: ['5'] },
    expect: { results: [], output: ['i32:1', 'i32:4', 'i32:9', 'i32:16', 'i32:25'] },
  },
  {
    id: 'switch',
    title: 'Jump table',
    blurb: 'br_table picks a branch by number: one instruction, many exits. Out-of-range values take the last (default) label.',
    source: `(module
  ;; 0 = sunday ... 6 = saturday; returns 1 on weekends, 0 on weekdays, -1 otherwise
  (func (export "weekend") (param $day i32) (result i32)
    (block $other
      (block $weekday
        (block $weekend
          (br_table $weekend $weekday $weekday $weekday $weekday $weekday $weekend $other
            (local.get $day)))
        (return (i32.const 1)))
      (return (i32.const 0)))
    (i32.const -1)))
`,
    run: { export: 'weekend', args: ['6'] },
    expect: { results: ['1'] },
  },
  {
    id: 'gc',
    title: 'Garbage collection',
    blurb:
      'Structs and arrays live on the heap. Each turn makes a throwaway pair; every 100th number joins a list that stays live. Watch the heap fill, then the collector free what nothing points to.',
    source: `(module
  ;; a list node and a pair, both on the garbage-collected heap
  (type $node (struct (field $val i32) (field $next (ref null $node))))
  (type $pair (array (mut i32)))
  (global $kept (mut (ref null $node)) (ref.null $node))

  ;; adds up i * i for i = 1 .. n, keeping every 100th i in a list
  (func (export "squares") (param $n i32) (result i32)
    (local $i i32) (local $sum i32) (local $p (ref $pair))
    (block $done
      (loop $again
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br_if $done (i32.gt_u (local.get $i) (local.get $n)))
        ;; garbage: nothing points to this pair after the next turn
        (local.set $p (array.new $pair (local.get $i) (i32.const 2)))
        (array.set $pair (local.get $p) (i32.const 1)
          (i32.mul (local.get $i) (local.get $i)))
        (local.set $sum (i32.add (local.get $sum)
          (array.get $pair (local.get $p) (i32.const 1))))
        ;; live: every 100th number is linked onto $kept
        (if (i32.eqz (i32.rem_u (local.get $i) (i32.const 100)))
          (then (global.set $kept
            (struct.new $node (local.get $i) (global.get $kept)))))
        (br $again)))
    (local.get $sum)))
`,
    run: { export: 'squares', args: ['1500'] },
    expect: { results: ['1126125250'] },
  },
  {
    id: 'threads',
    title: 'Threads and a data race',
    blurb:
      'Two threads count to 50 each, twice: once with an atomic add, once by reading, adding one and writing back. Step through and watch them take turns, and the plain counter lose every other update. The call waits for both with memory.atomic.wait32.',
    source: `(module
  ;; thread.spawn starts f(arg) on a new thread (the debugger's host provides it)
  (import "thread" "spawn" (func $spawn (param funcref i32) (result i32)))
  ;; a shared memory: 0 holds the atomic counter, 4 the threads still working,
  ;; 8 the plain counter
  (memory 1 1 shared)
  (elem declare func $worker)

  (func $worker (param $n i32)
    (local $v i32)
    (loop $again
      ;; read the plain counter...
      (local.set $v (i32.load (i32.const 8)))
      ;; ...the atomic add can't be split, so no update is lost...
      (drop (i32.atomic.rmw.add (i32.const 0) (i32.const 1)))
      (local.set $n (i32.sub (local.get $n) (i32.const 1)))
      ;; ...and write back what was read, plus one: the other thread may have
      ;; written in between, and its update is lost
      (i32.store (i32.const 8) (i32.add (local.get $v) (i32.const 1)))
      (br_if $again (local.get $n)))
    ;; one thread fewer at work: wake the waiting call
    (drop (i32.atomic.rmw.sub (i32.const 4) (i32.const 1)))
    (drop (memory.atomic.notify (i32.const 4) (i32.const 1))))

  ;; returns the atomic count and the plain count
  (func (export "count") (param $n i32) (result i32 i32)
    (local $left i32)
    (i32.atomic.store (i32.const 4) (i32.const 2))
    (drop (call $spawn (ref.func $worker) (local.get $n)))
    (drop (call $spawn (ref.func $worker) (local.get $n)))
    ;; sleep until no thread is still working
    (block $done
      (loop $wait
        (local.set $left (i32.atomic.load (i32.const 4)))
        (br_if $done (i32.eqz (local.get $left)))
        (drop (memory.atomic.wait32 (i32.const 4) (local.get $left) (i64.const -1)))
        (br $wait)))
    (i32.atomic.load (i32.const 0))
    (i32.load (i32.const 8))))
`,
    run: { export: 'count', args: ['50'] },
    expect: { results: ['100', '50'] },
  },
  {
    id: 'trap',
    title: 'A trap',
    blurb: 'Dividing by zero traps: the machine stops where it is, with the stack and frames left on show.',
    source: `(module
  (func $average (param $total i32) (param $count i32) (result i32)
    (i32.div_s (local.get $total) (local.get $count)))
  (func (export "average") (param $total i32) (param $count i32) (result i32)
    (call $average (local.get $total) (local.get $count))))
`,
    run: { export: 'average', args: ['10', '0'] },
    expect: { trap: 'integer divide by zero' },
  },
];
