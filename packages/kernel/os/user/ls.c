// ls: lists the files, with their sizes. The root directory is a file of
// 32-byte entries (fs.h): a 2-byte inode number and a 30-byte name.
#include "user.h"

struct dirent {
  unsigned short inum;
  char name[30];
};

int main(void) {
  int fd = open(".", O_RDONLY);
  if (fd < 0) return 1;
  struct dirent de;
  while (read(fd, &de, sizeof(de)) == sizeof(de)) {
    if (de.inum == 0) continue;
    char name[31];
    memmove(name, de.name, 30);
    name[30] = 0;
    struct stat st;
    if (stat(name, &st) < 0) continue;
    const char *kind = st.type == T_DEV ? "  device" : st.type == T_DIR ? "  directory" : "";
    printf("%-14s %7d%s\n", name, st.size, kind);
  }
  return 0;
}
