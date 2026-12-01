// The command an editor starts: `pane-language-server --stdio`.
import { runStdio } from './stdio';

runStdio(process.stdin, process.stdout, (code) => process.exit(code));
