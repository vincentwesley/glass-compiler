// Glass OS: init, the first program. It opens the console as standard input,
// output and error, starts the shell, and from then on collects every
// process that exits without a parent; when the shell exits, it starts another.
#include "user.h"

int main(void) {
  if (open("console", O_RDWR) < 0) halt(1);
  dup(0); // standard output
  dup(0); // standard error
  for (;;) {
    int pid = fork();
    if (pid < 0) halt(2);
    if (pid == 0) {
      char *argv[] = {"sh", 0};
      exec("sh", argv);
      printf("init: can't run sh\n");
      exit(1);
    }
    for (;;) {
      int w = wait(0);
      if (w == pid) break; // the shell is gone: start a new one
      if (w < 0) halt(3);
    }
  }
}
