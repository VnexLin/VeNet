// Error codes (VN-xxxx). Meanings, causes and fixes: docs/ERRORS.md.
// The core sends `{code, error}` for failed requests and `{code, message}` for
// takeover problems; Tauri commands return strings already tagged `[VN-S…] …`.

export interface Problem {
  code: string;
  message: string;
}

/** Codes produced by the GUI itself (see crates/venet-common/src/errcode.rs). */
export const GUI_CODES = {
  unreachable: "VN-C102",
  token: "VN-C103",
  http: "VN-C104",
} as const;

export const tagged = (code: string, message: string) => `[${code}] ${message}`;

export const formatProblem = (p: Problem) => tagged(p.code, p.message);

/** An error whose message is `[code] text`, with the code kept apart. */
export class CodedError extends Error {
  constructor(
    readonly code: string,
    readonly text: string,
  ) {
    super(tagged(code, text));
  }
}
