/**
 * jsdom 29 on Node 26 exposes no `localStorage` (the getter returns undefined
 * unless Node is started with --localstorage-file), so anything that mirrors
 * state into it would crash. Vitest's jsdom environment therefore gets a
 * throwaway in-memory Storage, matching the shim draftStore.test.ts had to
 * write for itself.
 */

class MemoryStorage implements Storage {
  private values = new Map<string, string>();

  get length(): number {
    return this.values.size;
  }

  clear(): void {
    this.values.clear();
  }

  getItem(key: string): string | null {
    return this.values.has(key) ? (this.values.get(key) as string) : null;
  }

  key(index: number): string | null {
    return Array.from(this.values.keys())[index] ?? null;
  }

  removeItem(key: string): void {
    this.values.delete(key);
  }

  setItem(key: string, value: string): void {
    this.values.set(key, String(value));
  }
}

const install = (target: Record<string, unknown>, name: string) => {
  if (target[name]) return;
  Object.defineProperty(target, name, {
    value: new MemoryStorage(),
    configurable: true,
    enumerable: false,
    writable: true,
  });
};

install(globalThis as unknown as Record<string, unknown>, 'localStorage');
if (typeof window !== 'undefined') {
  install(window as unknown as Record<string, unknown>, 'localStorage');
}
