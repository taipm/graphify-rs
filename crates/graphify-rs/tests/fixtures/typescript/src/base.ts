export interface Named { name: string; label(): string }
export class Base {
  id = 0;
  ping(): number { return this.id; }
}
export enum Color { Red, Green = 5 }
export type Id = string;
export namespace NS { export function inner(): number { return 1; } }
