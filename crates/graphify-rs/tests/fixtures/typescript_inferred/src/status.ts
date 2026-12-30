export class ParseStatus {
  dirty(): void {}
}

export function label(): string {
  return "x";
}

export function collect(fn: () => string): string[] {
  return [fn()];
}
