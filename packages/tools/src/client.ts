// The playground's LSP client: the real server (src/lsp/server.ts) in the
// page, joined by an in-memory channel instead of stdio. Every message both
// ways is kept for the Messages panel, exactly as it would be framed.
import { PaneLanguageServer, type Message } from './lsp/server';

/* eslint-disable @typescript-eslint/no-explicit-any -- LSP payloads are JSON */
export interface Logged {
  n: number;
  dir: 'out' | 'in';
  msg: Message;
  /** Bytes on the wire: the JSON plus its Content-Length header. */
  bytes: number;
}

export class PageClient {
  private server: PaneLanguageServer;
  private nextId = 1;
  private answers = new Map<number, Message>();
  readonly log: Logged[] = [];
  private n = 0;
  onDiagnostics: (params: any) => void = () => {};
  onLog: () => void = () => {};

  /** Notifications from the server, handed to the page after the server's call returns (so a page error is the page's, not swallowed by the server). */
  private inbox: Message[] = [];

  constructor() {
    this.server = new PaneLanguageServer((m) => {
      this.record('in', m);
      if (m.id !== undefined && m.method === undefined) this.answers.set(m.id as number, m);
      else this.inbox.push(m);
    });
  }

  private deliver() {
    for (const m of this.inbox.splice(0)) if (m.method === 'textDocument/publishDiagnostics') this.onDiagnostics(m.params);
  }

  private record(dir: 'out' | 'in', msg: Message) {
    const json = JSON.stringify(msg);
    const len = new TextEncoder().encode(json).length;
    this.log.push({ n: ++this.n, dir, msg, bytes: len + `Content-Length: ${len}\r\n\r\n`.length });
    if (this.log.length > 400) this.log.splice(0, this.log.length - 400);
    this.onLog();
  }

  /** The server answers at once (it is in the page), so requests are synchronous here. */
  request<T = any>(method: string, params: unknown): T {
    const id = this.nextId++;
    const m: Message = { jsonrpc: '2.0', id, method, params };
    this.record('out', m);
    this.server.handle(m);
    this.deliver();
    const a = this.answers.get(id);
    this.answers.delete(id);
    if (!a) throw new Error(`No answer to ${method}.`);
    if (a.error) throw new Error(a.error.message);
    return a.result as T;
  }

  notify(method: string, params: unknown) {
    const m: Message = { jsonrpc: '2.0', method, params };
    this.record('out', m);
    this.server.handle(m);
    this.deliver();
  }
}
