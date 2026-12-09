// jest-axe ships no types. Only what src/test/axe.ts uses is declared.
declare module "jest-axe" {
  import type { AxeResults, RunOptions, Spec } from "axe-core";

  export function configureAxe(
    options?: RunOptions & { globalOptions?: Spec },
  ): (html: Element | string, options?: RunOptions) => Promise<AxeResults>;
}
