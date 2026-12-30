export const LIMIT = 100;

export class Counter {
  value = 0;

  bump(): number {
    this.value += 1;
    return normalize(this.value);
  }
}

export function normalize(v: number): number {
  return v % LIMIT;
}

export type Flag = "on" | "off";
