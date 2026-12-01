// strace: runs a program and prints every system call it (and its children) makes.
#include "user.h"

int main(int argc, char **argv) {
  if (argc < 2) {
    fprintf(2, "usage: strace program args...\n");
    return 1;
  }
  trace(1);
  exec(argv[1], argv + 1);
  trace(0);
  fprintf(2, "strace: can't run %s\n", argv[1]);
  return 1;
}
