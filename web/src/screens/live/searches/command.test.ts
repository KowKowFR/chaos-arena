import { describe, expect, it } from "vitest";
import { MAX_COMMAND_CHARS, formatCommand, toolTag } from "./command.ts";

describe("toolTag", () => {
  it.each([
    ["promql", "promql"],
    ["pods", "k8s"],
    ["events", "k8s"],
    ["describe", "k8s"],
    ["rollout_history", "k8s"],
    ["logs", "logs"],
    ["restart", "action"],
    ["scale", "action"],
    ["rollback", "action"],
    ["set_memory_limit", "action"],
    ["declare", "declare"],
  ])("tags %s as %s", (tool, tag) => {
    expect(toolTag(tool)).toBe(tag);
  });

  it.each(["exec", "", "PROMQL", "constructor", "__proto__", "toString"])(
    "tags %j, which is not a tool, as unknown",
    (tool) => {
      expect(toolTag(tool)).toBe("unknown");
    },
  );
});

describe("formatCommand, the eleven tools", () => {
  it.each<[string, Record<string, unknown>, string]>([
    [
      "promql",
      { query: 'rate(http_errors_total{service="notifier"}[30s])' },
      'rate(http_errors_total{service="notifier"}[30s])',
    ],
    ["pods", {}, "get pods -n arena"],
    ["pods", { service: "tasks" }, "get pods -n arena --service tasks"],
    ["pods", { service: null }, "get pods -n arena"],
    ["events", {}, "get events -n arena"],
    ["events", { service: "gateway" }, "get events -n arena --service gateway"],
    ["logs", { service: "tasks" }, "tasks"],
    ["logs", { service: "tasks", lines: 50 }, "tasks --tail 50"],
    [
      "logs",
      { service: "tasks", pod: "tasks-7d9f-x2k", lines: 20, previous: true },
      "tasks --pod tasks-7d9f-x2k --tail 20 --previous",
    ],
    [
      "logs",
      { service: "tasks", pod: null, lines: null, previous: false },
      "tasks",
    ],
    [
      "describe",
      { kind: "pod", name: "tasks-7d9f-x2k" },
      "describe pod tasks-7d9f-x2k -n arena",
    ],
    [
      "describe",
      { kind: "deployment", name: "notifier" },
      "describe deployment notifier -n arena",
    ],
    [
      "rollout_history",
      { service: "tasks" },
      "rollout history deployment/tasks -n arena",
    ],
    ["restart", { service: "tasks" }, "restart tasks"],
    ["scale", { service: "tasks", replicas: 3 }, "scale tasks --replicas 3"],
    ["rollback", { service: "gateway" }, "rollback gateway"],
    [
      "set_memory_limit",
      { service: "tasks", limit_mib: 512 },
      "set_memory_limit tasks --limit 512Mi",
    ],
    [
      "declare",
      { service: "tasks", kind: "network_latency" },
      "declare(service=tasks, kind=network_latency)",
    ],
  ])("prints %s %j as `%s`", (tool, args, command) => {
    expect(formatCommand(tool, args)).toBe(command);
  });

  it("puts a query written on several lines on one", () => {
    const query = "sum by (service) (\n\trate(http_requests_total[1m])\n)  ";

    expect(formatCommand("promql", { query })).toBe(
      "sum by (service) ( rate(http_requests_total[1m]) )",
    );
  });

  it("leaves out the arguments a tool does not document", () => {
    expect(formatCommand("restart", { service: "tasks", force: true })).toBe(
      "restart tasks",
    );
  });

  it("prints a value out of the referee's bounds as it was asked", () => {
    expect(formatCommand("scale", { service: "tasks", replicas: 40 })).toBe(
      "scale tasks --replicas 40",
    );
    expect(formatCommand("restart", { service: "postgres" })).toBe(
      "restart postgres",
    );
  });

  it("quotes a value that is not a plain name", () => {
    expect(formatCommand("restart", { service: "tasks; rm -rf /" })).toBe(
      'restart "tasks; rm -rf /"',
    );
    expect(
      formatCommand("declare", { service: "tasks, kind=x)", kind: "a b" }),
    ).toBe('declare(service="tasks, kind=x)", kind="a b")');
  });
});

describe("formatCommand, what a model can send", () => {
  it("prints a tool that does not exist with its arguments as JSON", () => {
    expect(formatCommand("exec", { pod: "tasks", cmd: "rm -rf /" })).toBe(
      'exec {"pod":"tasks","cmd":"rm -rf /"}',
    );
    expect(formatCommand("exec", {})).toBe("exec");
    expect(formatCommand("", {})).toBe('""');
    expect(formatCommand("drop table", {})).toBe('"drop table"');
  });

  it.each(["constructor", "__proto__", "hasOwnProperty", "toString"])(
    "takes %s for a tool that does not exist",
    (tool) => {
      expect(formatCommand(tool, { a: 1 })).toBe(`${tool} {"a":1}`);
    },
  );

  it.each<[string, unknown]>([
    ["promql", { query: 42 }],
    ["promql", { query: "   " }],
    ["logs", { lines: 50 }],
    ["logs", { service: "tasks", lines: "fifty" }],
    ["logs", { service: "tasks", lines: 1.5 }],
    ["logs", { service: "tasks", previous: "yes" }],
    ["pods", { service: ["tasks"] }],
    ["describe", { kind: "pod" }],
    ["rollout_history", { service: { name: "tasks" } }],
    ["scale", { service: "tasks" }],
    ["scale", { service: "tasks", replicas: "3" }],
    ["scale", { service: "tasks", replicas: Number.NaN }],
    ["set_memory_limit", { service: "tasks", limit_mib: null }],
    ["declare", { service: "tasks" }],
    ["restart", { toString: "tasks" }],
  ])("prints %s with unexpected arguments %j raw", (tool, args) => {
    expect(formatCommand(tool, args)).toBe(`${tool} ${JSON.stringify(args)}`);
  });

  it("prints the name alone when a required argument is missing from none", () => {
    expect(formatCommand("promql", {})).toBe("promql");
    expect(formatCommand("declare", {})).toBe("declare");
  });

  it.each<[unknown, string]>([
    [null, "restart null"],
    [undefined, "restart"],
    ["tasks", 'restart "tasks"'],
    [["tasks"], 'restart ["tasks"]'],
    [7, "restart 7"],
  ])("does not throw on arguments that are %j", (args, command) => {
    expect(formatCommand("restart", args)).toBe(command);
  });

  it("does not throw on a tool name that is not text", () => {
    expect(formatCommand(42 as unknown as string, {})).toBe("42");
    expect(formatCommand(null as unknown as string, { a: 1 })).toBe(
      'null {"a":1}',
    );
  });

  it("does not throw on arguments JSON cannot write", () => {
    const loop: Record<string, unknown> = {};
    loop.self = loop;

    expect(formatCommand("exec", loop)).toBe("exec");
  });

  it("shows line breaks and invisible characters as escape sequences", () => {
    expect(formatCommand("restart", { service: "tasks\nnotifier" })).toBe(
      'restart "tasks\\nnotifier"',
    );
    // A right-to-left override would display the rest of the line reversed.
    expect(formatCommand("promql", { query: "up‮)1(etar" })).toBe(
      "up\\u{202e})1(etar",
    );
    expect(formatCommand("exec", { a: "\u001b[2J" })).toBe(
      'exec {"a":"\\u001b[2J"}',
    );
  });

  it("stays on one line and within its length whatever it is given", () => {
    const command = formatCommand("promql", { query: "x".repeat(5000) });

    expect(command).toHaveLength(MAX_COMMAND_CHARS);
    expect(command.endsWith("…")).toBe(true);
    expect(
      formatCommand("exec", { blob: "line\n".repeat(2000) }),
    ).not.toContain("\n");
  });
});
