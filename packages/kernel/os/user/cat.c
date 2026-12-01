// cat: copies files (or standard input) to standard output.
#include "user.h"

static char buf[512];

static int copy(int fd) {
  int n;
  while ((n = read(fd, buf, sizeof(buf))) > 0)
    if (write(1, buf, n) != n) return -1;
  return n;
}

int main(int argc, char **argv) {
  if (argc < 2) return copy(0) < 0;
  for (int i = 1; i < argc; i++) {
    int fd = open(argv[i], O_RDONLY);
    if (fd < 0) {
      fprintf(2, "cat: can't open %s\n", argv[i]);
      return 1;
    }
    copy(fd);
    close(fd);
  }
  return 0;
}
