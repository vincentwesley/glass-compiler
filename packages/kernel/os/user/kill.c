// kill: ends processes by pid.
#include "user.h"

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++)
    if (kill(atoi(argv[i])) < 0) fprintf(2, "kill: no process %s\n", argv[i]);
  return 0;
}
