// Glass OS: the shell. It reads a line, splits it into words and runs it:
//   cmd args...        run a program, and wait for it
//   cmd < in > out     read from and write to files
//   a | b | c          connect programs with pipes
//   cmd &              run it without waiting
// A program is a file. If there is no file by the name, the shell tries
// name.wasm, which it runs under wasm (Glass Wasm, compiled for this machine).
#include "user.h"

#define MAXWORDS 24
#define MAXCMDS 4

struct cmd {
  char *argv[MAXWORDS];
  char *in, *out;
};

static void fail(const char *what) {
  fprintf(2, "sh: %s\n", what);
  exit(1);
}

// Runs one command in this (child) process: redirection, then exec.
static void run(struct cmd *c) {
  if (c->in) {
    close(0);
    if (open(c->in, O_RDONLY) != 0) {
      fprintf(2, "sh: can't open %s\n", c->in);
      exit(1);
    }
  }
  if (c->out) {
    close(1);
    if (open(c->out, O_WRONLY | O_CREATE | O_TRUNC) != 1) {
      fprintf(2, "sh: can't create %s\n", c->out);
      exit(1);
    }
  }
  char *name = c->argv[0];
  exec(name, c->argv);
  // Not a program file: name.wasm, or name itself, under wasm.
  char path[40];
  uint n = strlen(name);
  int is_wasm = n > 5 && strcmp(name + n - 5, ".wasm") == 0;
  if (!is_wasm && n + 6 <= sizeof(path)) {
    strcpy(path, name);
    strcpy(path + n, ".wasm");
  } else {
    strcpy(path, n < sizeof(path) ? name : "");
  }
  struct stat st;
  if (path[0] && stat(path, &st) == 0) {
    char *argv[MAXWORDS + 1];
    argv[0] = "wasm";
    argv[1] = path;
    int i;
    for (i = 1; c->argv[i] && i + 1 < MAXWORDS; i++) argv[i + 1] = c->argv[i];
    argv[i + 1] = 0;
    exec("wasm", argv);
  }
  fprintf(2, "sh: %s: no such program\n", name);
  exit(1);
}

// Splits line into commands; returns how many (0 for an empty line, -1 for an error).
static int parse(char *line, struct cmd *cmds, int *background) {
  int n = 0, w = 0;
  char **target = 0;
  memset(cmds, 0, sizeof(struct cmd) * MAXCMDS);
  *background = 0;
  for (char *s = line; *s;) {
    if (*s == ' ' || *s == '\t' || *s == '\n') {
      *s++ = 0;
      continue;
    }
    if (*s == '|') {
      *s++ = 0;
      if (w == 0 || n + 1 >= MAXCMDS) return -1;
      n++;
      w = 0;
      continue;
    }
    if (*s == '<' || *s == '>') {
      target = *s == '<' ? &cmds[n].in : &cmds[n].out;
      *s++ = 0;
      continue;
    }
    if (*s == '&') {
      *s++ = 0;
      *background = 1;
      continue;
    }
    char *word = s;
    while (*s && !strchr(" \t\n|<>&", *s)) s++;
    if (target) {
      *target = word;
      target = 0;
    } else {
      if (w + 1 >= MAXWORDS) return -1;
      cmds[n].argv[w++] = word;
    }
  }
  if (target) return -1;
  if (w == 0) return n == 0 ? 0 : -1;
  return n + 1;
}

int main(void) {
  static char line[256];
  struct cmd cmds[MAXCMDS];
  for (;;) {
    write(1, "$ ", 2);
    gets(line, sizeof(line));
    if (line[0] == 0) break; // the end of the input (Control-D)
    int bg, n = parse(line, cmds, &bg);
    if (n < 0) {
      fprintf(2, "sh: can't parse that\n");
      continue;
    }
    if (n == 0) continue;
    if (strcmp(cmds[0].argv[0], "exit") == 0) break;
    // Fork one child per command, each reading the pipe from the one before.
    int pids[MAXCMDS], prev = -1;
    for (int i = 0; i < n; i++) {
      int p[2] = {-1, -1};
      if (i + 1 < n && pipe(p) < 0) fail("pipe");
      pids[i] = fork();
      if (pids[i] < 0) fail("fork");
      if (pids[i] == 0) {
        if (prev >= 0) {
          close(0);
          dup(prev);
          close(prev);
        }
        if (p[1] >= 0) {
          close(1);
          dup(p[1]);
          close(p[0]);
          close(p[1]);
        }
        run(&cmds[i]);
      }
      if (prev >= 0) close(prev);
      if (p[1] >= 0) close(p[1]);
      prev = p[0];
    }
    if (bg) {
      printf("[%d]\n", pids[n - 1]);
      continue;
    }
    // Wait for every command of this line (a background one may finish meanwhile).
    for (int left = n; left > 0;) {
      int w = wait(0);
      if (w < 0) break;
      for (int i = 0; i < n; i++)
        if (pids[i] == w) left--;
    }
  }
  return 0;
}
