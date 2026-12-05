// My Rings: saved chains of tools. Rust decides which steps can follow: this file has no rules of its own.
import type { Option, Ring, Step, Tool } from "./contract";

/** The password options of the steps. The app asks for them when the ring runs, because a ring never keeps a password. */
export const secrets = (ring: Ring, tools: Tool[]): Option[] =>
  ring.steps.flatMap((step) => tools.find((tool) => tool.id === step.tool)?.options.filter((option) => option.kind === "password") ?? []);

/** The index of the first step that cannot follow the steps before it, or -1. next: the command next_tools for these steps. */
export async function badStep(steps: Step[], next: (before: string[]) => Promise<string[]>) {
  const fits = await Promise.all(steps.map(async (step, i) => (await next(steps.slice(0, i).map((one) => one.tool))).includes(step.tool)));
  return fits.indexOf(false);
}

/**
 * The parts of the job: the first step, and the rest (Job.then). Each step gets the passwords of its own options.
 * joins: a step joins the files, so all the files go in one job. If not, each file runs alone, with its own password and failure.
 */
export function chain(ring: Ring, tools: Tool[], passwords: Record<string, string>) {
  const [first, ...rest] = ring.steps.map(({ tool, options }): Step => {
    const own = secrets({ ...ring, steps: [{ tool, options }] }, tools).map((option) => [option.id, passwords[option.id] ?? ""]);
    return { tool, options: { ...options, ...Object.fromEntries(own) } };
  });
  const joins = ring.steps.some((step) => tools.find((tool) => tool.id === step.tool)?.joins);
  return { first: first!, rest, joins };
}

/** The rings for the home screen: the rings that fit come first. all: false shows only 3. */
export function shown(rings: Ring[], active: (ring: Ring) => boolean, all: boolean) {
  const sorted = [...rings.filter(active), ...rings.filter((ring) => !active(ring))];
  return all ? sorted : sorted.slice(0, 3);
}

/** A copy of the list with the item at `from` moved to `to`. */
export function move<T>(list: T[], from: number, to: number) {
  const copy = [...list];
  copy.splice(to, 0, ...copy.splice(from, 1));
  return copy;
}
