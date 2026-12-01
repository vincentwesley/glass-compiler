// The LSP server over standard input and output, for editors: messages framed
// with a Content-Length header, as the base protocol says.
//   node pane-language-server.cjs --stdio

import { ErrorCodes, PaneLanguageServer, type Message } from './server';

export function runStdio(input: NodeJS.ReadableStream, output: NodeJS.WritableStream, onExit: (code: number) => void): void {
  const send = (m: Message) => {
    const body = Buffer.from(JSON.stringify(m), 'utf8');
    output.write(`Content-Length: ${body.length}\r\n\r\n`);
    output.write(body);
  };
  const server = new PaneLanguageServer(send);
  let buf = Buffer.alloc(0);
  input.on('data', (chunk: Buffer) => {
    buf = Buffer.concat([buf, chunk]);
    for (;;) {
      const head = buf.indexOf('\r\n\r\n');
      if (head < 0) return;
      const m = /Content-Length:\s*(\d+)/i.exec(buf.subarray(0, head).toString('ascii'));
      if (!m) {
        buf = buf.subarray(head + 4); // a header without a length: skip it
        continue;
      }
      const len = Number(m[1]);
      if (buf.length < head + 4 + len) return;
      const body = buf.subarray(head + 4, head + 4 + len).toString('utf8');
      buf = buf.subarray(head + 4 + len);
      let msg: Message;
      try {
        msg = JSON.parse(body) as Message;
      } catch {
        send({ jsonrpc: '2.0', id: null, error: { code: ErrorCodes.ParseError, message: 'The message is not valid JSON.' } });
        continue;
      }
      server.handle(msg);
      if (server.exitCode !== null) {
        onExit(server.exitCode);
        return;
      }
    }
  });
  input.on('end', () => onExit(server.exitCode ?? 1));
}
