# Pane for VS Code

Pane is the small teaching language of [Glass Compiler](https://vincentwesley.github.io/glass-compiler/),
part of the [Glass series](https://vincentwesley.github.io/glass-compiler/series/):
computers you can see through. This extension gives `.pane` files:

- errors as you type, including the compiler's own, and warnings for what will
  fail when the program runs, in the VM's own words;
- hover, go to definition, find references and highlights;
- rename that refuses to change what another name means;
- an outline, completion, signature help, folding and formatting.

It runs the Pane language server, which is written by hand over the Language
Server Protocol with no dependencies. The same server runs in the browser in
the [playground](https://vincentwesley.github.io/glass-compiler/tools/), which
shows every message.

MIT licence. Made by Vin, Vin's Atelier. Provided as is, with no warranty.
Source: https://github.com/vincentwesley/glass-compiler/tree/main/packages/tools
