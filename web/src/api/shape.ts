/**
 * The check made on every answer before a screen reads it.
 *
 * The generated types only exist at compile time, and the server is written
 * by other people. What is checked at run time is deliberately shallow: the
 * answer is a JSON object and each of its top-level fields is of the right
 * JSON kind. That is enough to tell the object an endpoint returns from an
 * HTML page, an error body sent with a 200, the answer of another route or
 * of another version, which are the ways a response really goes wrong. What
 * is inside the fields is the business of the contract tests: the samples
 * written by the Rust serializer compile against the same generated types.
 *
 * The description of a response is not written freely: {@link Shape} derives
 * it from the generated type, field by field. A field added, removed, or
 * turned nullable in Rust stops `shapes.ts` from compiling until it is
 * updated, so the check cannot go stale without anyone noticing.
 */

type JsonKind<V> = V extends string
  ? "string"
  : V extends number
    ? "number"
    : V extends boolean
      ? "boolean"
      : V extends readonly unknown[]
        ? "array"
        : V extends object
          ? "object"
          : never;

type FieldKind<V> = null extends V
  ? `${JsonKind<NonNullable<V>>}|null`
  : JsonKind<V>;

/** The JSON kind of every top-level field of `T`, none left out. */
export type Shape<T> = { readonly [K in keyof T]-?: FieldKind<T[K]> };

/** A response type, with the name used when an answer does not match it. */
export type ResponseShape<T> = {
  readonly name: string;
  readonly fields: Shape<T>;
};

function kindOf(value: unknown): string {
  if (value === null) {
    return "null";
  }
  if (Array.isArray(value)) {
    return "array";
  }
  return typeof value;
}

/**
 * What stops `value` from being the response `shape` describes, in a few
 * words for a developer, or `null` when nothing does. Names fields and
 * kinds only, never a value.
 */
export function mismatch<T>(
  value: unknown,
  shape: ResponseShape<T>,
): string | null {
  if (kindOf(value) !== "object") {
    return `expected ${shape.name} (an object), got ${kindOf(value)}`;
  }
  const record = value as Record<string, unknown>;
  for (const [field, expected] of Object.entries<string>(shape.fields)) {
    const actual = field in record ? kindOf(record[field]) : "nothing";
    if (!expected.split("|").includes(actual)) {
      return `${shape.name}.${field}: expected ${expected}, got ${actual}`;
    }
  }
  return null;
}

/** Whether `value` passes the check of `shape`. */
export function matches<T>(
  value: unknown,
  shape: ResponseShape<T>,
): value is T {
  return mismatch(value, shape) === null;
}
