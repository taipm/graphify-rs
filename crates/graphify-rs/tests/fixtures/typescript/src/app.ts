import { Counter, normalize } from "./util";
import Foo from "./foo";
import { shout } from "@lib/helpers";
import type { Flag } from "./util";

export function run(): number {
  const c = new Counter();
  const v = c.bump();
  const foo = new Foo();
  foo.ping();
  shout("ok");
  return helper(v);
}

function helper(v: number): number {
  return normalize(v) + 1;
}

export function flagName(flag: Flag): string {
  return flag;
}
