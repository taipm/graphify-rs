export function loose(value: { dirty(): void }): void {
  value.dirty();
}
