import { ParseStatus, collect, label } from "./status";

export function parse(status: ParseStatus): void {
  status.dirty();
}

export function build(): void {
  const local = new ParseStatus();
  local.dirty();
  collect(label);
}

export const table = { run: label };

function localLabel(): string {
  return "y";
}

export function sameFile(): void {
  collect(localLabel);
}

export const localTable = { run: localLabel };
