// wc: counts lines, words and bytes.
#include "user.h"

static char buf[512];

int main(int argc, char **argv) {
  int fd = argc > 1 ? open(argv[1], O_RDONLY) : 0;
  if (fd < 0) {
    fprintf(2, "wc: can't open %s\n", argv[1]);
    return 1;
  }
  int lines = 0, words = 0, bytes = 0, inword = 0, n;
  while ((n = read(fd, buf, sizeof(buf))) > 0) {
    for (int i = 0; i < n; i++) {
      bytes++;
      if (buf[i] == '\n') lines++;
      if (strchr(" \t\r\n", buf[i])) inword = 0;
      else if (!inword) inword = 1, words++;
    }
  }
  printf("%d %d %d%s%s\n", lines, words, bytes, argc > 1 ? " " : "", argc > 1 ? argv[1] : "");
  return 0;
}
