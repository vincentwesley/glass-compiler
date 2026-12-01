export interface Step {
  method: string;
  params: Record<string, unknown>;
  request: boolean;
}
export interface Case {
  name: string;
  about: string;
  raw?: boolean;
  text?: string;
  steps: Step[];
}
export const CASES: Case[];
export const URI: string;
export function messages(c: Case): Record<string, unknown>[];
