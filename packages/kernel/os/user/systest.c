// systest: known-answer tests for every system call. Each check prints ok or
// FAIL with what it saw; the last line is the count. The machine's Rust tests
// boot Glass OS, type `systest` at the shell and read that line.
#include "user.h"

static int passed, failed;

static void check(int ok, const char *what, int got) {
  if (ok) passed++;
  else failed++;
  printf("%s %s", ok ? "ok  " : "FAIL", what);
  if (!ok) printf(" (got %d)", got);
  printf("\n");
}

#define CHECK(cond, what, got) check((cond), (what), (got))

static void test_process(void) {
  int me = getpid();
  CHECK(me > 1, "getpid is a pid", me);
  int pid = fork();
  if (pid == 0) exit(42);
  int status = -7;
  int w = wait(&status);
  CHECK(w == pid, "fork, then wait returns the child", w);
  CHECK(status == 42, "exit's status reaches wait", status);
  CHECK(wait(0) == -1, "wait with no children is -1", -1);
  CHECK(getpid() == me, "fork leaves the parent's pid", getpid());
}

static void test_pipe(void) {
  int p[2];
  CHECK(pipe(p) == 0, "pipe", -1);
  CHECK(write(p[1], "abc", 3) == 3, "write to a pipe", -1);
  char buf[8] = {0};
  int n = read(p[0], buf, sizeof(buf));
  CHECK(n == 3 && memcmp(buf, "abc", 3) == 0, "read from a pipe", n);
  int pid = fork();
  if (pid == 0) {
    close(p[0]);
    for (int i = 0; i < 100; i++) write(p[1], "0123456789", 10); // more than the pipe holds
    exit(0);
  }
  close(p[1]);
  int total = 0;
  while ((n = read(p[0], buf, sizeof(buf))) > 0) total += n;
  wait(0);
  CHECK(total == 1000, "a pipe carries more than it holds", total);
  CHECK(n == 0, "read is 0 once the writer has gone", n);
  CHECK(close(p[0]) == 0, "close", -1);
  CHECK(close(p[0]) == -1, "close twice is -1", 0);
}

static char big[10000];

static void test_files(void) {
  for (int i = 0; i < (int)sizeof(big); i++) big[i] = 'a' + i % 26;
  int fd = open("systest.tmp", O_CREATE | O_RDWR);
  CHECK(fd >= 3, "open with O_CREATE", fd);
  int n = write(fd, big, sizeof(big));
  CHECK(n == sizeof(big), "write 10000 bytes (three blocks)", n);
  struct stat st;
  CHECK(fstat(fd, &st) == 0 && st.size == sizeof(big) && st.type == T_FILE, "fstat", st.size);
  int fd2 = dup(fd);
  CHECK(fd2 > fd, "dup", fd2);
  close(fd);
  close(fd2);
  fd = open("systest.tmp", O_RDONLY);
  static char back[10000];
  n = read(fd, back, sizeof(back));
  CHECK(n == sizeof(big) && memcmp(big, back, sizeof(big)) == 0, "read it back", n);
  CHECK(read(fd, back, 10) == 0, "read at the end is 0", -1);
  CHECK(write(fd, "x", 1) == -1, "write to a read-only file is -1", 0);
  close(fd);
  fd = open("systest.tmp", O_RDWR);
  fd2 = dup(fd);
  read(fd, back, 5);
  read(fd2, back + 5, 5);
  CHECK(memcmp(back, big, 10) == 0, "dup shares the offset", -1);
  close(fd);
  close(fd2);
  fd = open("systest.tmp", O_RDWR | O_TRUNC);
  fstat(fd, &st);
  CHECK(st.size == 0, "O_TRUNC empties a file", st.size);
  close(fd);
  CHECK(unlink("systest.tmp") == 0, "unlink", -1);
  CHECK(open("systest.tmp", O_RDONLY) == -1, "an unlinked file is gone", 0);
  CHECK(unlink("systest.tmp") == -1, "unlink twice is -1", 0);
  CHECK(open("no-such-file", O_RDONLY) == -1, "open a missing file is -1", 0);
  CHECK(open(".", O_RDWR) == -1, "the directory can't be written", 0);
}

static void test_memory(void) {
  char *a = sbrk(0);
  char *b = sbrk(3 * 4096);
  CHECK(a == b, "sbrk returns the old end", (int)b);
  b[0] = 1;
  b[3 * 4096 - 1] = 2;
  CHECK(sbrk(0) == a + 3 * 4096, "sbrk grows the heap", (int)sbrk(0));
  sbrk(-3 * 4096);
  CHECK(sbrk(0) == a, "sbrk shrinks it", (int)sbrk(0));
  CHECK(sbrk(0x7fffffff) == (char *)-1, "too much is -1", 0);
  CHECK(write(1, (char *)0x10, 4) == -1, "write from an unmapped address is -1", 0);
  CHECK(open((char *)0x10, O_RDONLY) == -1, "a path at a bad address is -1", 0);
  CHECK(fstat(0, (struct stat *)0x1000) == -1, "fstat into read-only code is -1", 0);
  CHECK(write(99, "x", 1) == -1, "a bad file descriptor is -1", 0);
}

static void test_exec(void) {
  int pid = fork();
  if (pid == 0) {
    close(1);
    open("systest.out", O_CREATE | O_WRONLY | O_TRUNC);
    char *argv[] = {"echo", "hi", "from", "exec", 0};
    exec("echo", argv);
    exit(9);
  }
  int status;
  wait(&status);
  char buf[32] = {0};
  int fd = open("systest.out", O_RDONLY);
  int n = read(fd, buf, sizeof(buf) - 1);
  close(fd);
  unlink("systest.out");
  CHECK(status == 0 && strcmp(buf, "hi from exec\n") == 0, "exec runs a program with its arguments", n);
  char *argv[] = {"nothing", 0};
  CHECK(exec("nothing", argv) == -1, "exec of a missing file is -1", 0);
  CHECK(exec("console", argv) == -1, "exec of a device is -1", 0);
}

static void test_kill_and_faults(void) {
  int pid = fork();
  if (pid == 0)
    for (;;) {
    }
  CHECK(kill(pid) == 0, "kill", -1);
  int status = 0;
  CHECK(wait(&status) == pid && status == -1, "a killed process exits with -1", status);
  CHECK(kill(9999) == -1, "kill of no process is -1", 0);
  pid = fork();
  if (pid == 0) {
    *(volatile int *)0 = 1; // a page fault: the kernel kills it
    exit(0);
  }
  wait(&status);
  CHECK(status == -1, "a store to address 0 kills the program", status);
  pid = fork();
  if (pid == 0) {
    *(volatile int *)0x1000 = 1; // its own code is read-only
    exit(0);
  }
  wait(&status);
  CHECK(status == -1, "a store into code kills the program", status);
}

static void test_time_and_ps(void) {
  int t0 = uptime();
  CHECK(sleep(3) == 0, "sleep", -1);
  int t1 = uptime();
  CHECK(t1 - t0 >= 3, "uptime moves on while sleeping", t1 - t0);
  struct procinfo pi[16];
  int n = ps(pi, 16), found = 0;
  for (int i = 0; i < n; i++)
    if (pi[i].pid == getpid() && strcmp(pi[i].name, "systest") == 0 && pi[i].state == 3) found = 1;
  CHECK(found, "ps lists this process, running", n);
  CHECK(trace(0) == 0, "trace", -1);
}

int main(void) {
  test_process();
  test_pipe();
  test_files();
  test_memory();
  test_exec();
  test_kill_and_faults();
  test_time_and_ps();
  printf("systest: %d passed, %d failed\n", passed, failed);
  return failed != 0;
}
