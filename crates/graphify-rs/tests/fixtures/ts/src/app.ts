import { Counter, normalize } from "./util";

export function run(): number {
  const c = new Counter();
  const v = c.bump();
  return helper(v);
}

function helper(v: number): number {
  return normalize(v) + 1;
}
