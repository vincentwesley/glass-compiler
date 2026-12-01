//! Known-answer tests: the demo programs the page ships, run to the end.

use glass_kernel::rv::session::{Session, Stop};

fn run(name: &str) -> String {
    let path = format!(
        "{}/../public/programs/{name}.elf",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut s = Session::new(&std::fs::read(path).unwrap(), 1 << 20).unwrap();
    assert_eq!(s.run(1_000_000), Stop::Off);
    assert_eq!(s.m.powered_off, Some(0));
    s.m.uart_text()
}

#[test]
fn traps() {
    let out = run("traps");
    assert!(out.contains("Hello from user mode!\n"), "{out}");
    assert!(out.contains("1 + 2 + ... + 2000 = 2001000\n"), "{out}");
    assert!(
        out.contains("Trap: illegal instruction 0x300022f3"),
        "{out}"
    );
    assert!(
        out.contains("Timer interrupts while user mode ran: 3\n"),
        "{out}"
    );
}

#[test]
fn paging() {
    let out = run("paging");
    assert_eq!(out.matches("Page fault at 0x008").count(), 3, "{out}");
    assert!(out.contains("\n600\n"), "{out}");
    assert!(out.contains("scause 13, address 0x00000010"), "{out}");
}
