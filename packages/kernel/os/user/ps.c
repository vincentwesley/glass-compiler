// ps: lists the processes.
#include "user.h"

int main(void) {
  static const char *states[] = {"unused", "sleeping", "runnable", "running", "zombie"};
  struct procinfo pi[16];
  int n = ps(pi, 16);
  printf("PID PPID STATE     MEMORY  CALLS NAME\n");
  for (int i = 0; i < n; i++)
    printf("%3d %4d %-9s %5dK %6d %s\n", pi[i].pid, pi[i].ppid, states[pi[i].state], pi[i].size / 1024,
           pi[i].syscalls, pi[i].name);
  return 0;
}
