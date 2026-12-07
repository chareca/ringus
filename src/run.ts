import { backend } from "./backend";
import type { ErrorCode, Step, Tool } from "./contract";
import { t } from "./i18n";

export type Failure = { files: string[]; code: ErrorCode };
type Call = (password?: string) => Promise<string[]>;

export function toCode(error: unknown): ErrorCode {
  if (typeof error === "string" && t(`error.${error}`) !== `error.${error}`) return error as ErrorCode;
  console.error(error); // The cause, because the user only sees "internal".
  return "internal";
}

/**
 * Runs the tool: one time for all the files (joins), or one time for each file. A failure does not stop the other files.
 * rest: the next tools of a ring (Job.then). joins: a step of the ring joins the files (default: the tool joins).
 */
export function start(job: {
  tool: Tool;
  files: string[];
  options: Record<string, string>;
  rest?: Step[];
  /** The ID of the ring that runs (Job.ring): Rust refuses the job if the ring changed. */
  ring?: string;
  joins?: boolean;
  outputDir?: string;
  progress: (ratio: number, group: string[]) => void;
  /** Adds the password, if the files need one. */
  open?: (group: string[], call: Call) => Promise<string[]>;
}) {
  // The setting "Files". "" is the folder of the original.
  const outputDir = job.outputDir ?? (localStorage.getItem("folder") || undefined);
  const groups = (job.joins ?? job.tool.joins) ? [job.files] : job.files.map((file) => [file]);
  const open = job.open ?? ((_: string[], call: Call) => call());
  let id = "";
  let stopped = false;

  async function all() {
    const outputs: string[] = [];
    const failures: Failure[] = [];
    /** Rust converted a file that does not permit copies (Progress.notice). */
    let noCopy = false;
    // A closed window continues its task. An error here must not stop the task.
    await backend.setBusy(true, false).catch(console.error);
    for (const [i, group] of groups.entries()) {
      job.progress(i / groups.length, group);
      try {
        if (stopped) throw "cancelled";
        outputs.push(...(await open(group, (password) => {
          id = crypto.getRandomValues(new Uint32Array(4)).join("-");
          return backend.run(
            // oxlint-disable-next-line unicorn/no-thenable -- The contract names the field "then". It is a list, not a function.
            { id, tool: job.tool.id, inputs: group, options: job.options, password, outputDir, then: job.rest, ring: job.ring },
            (p) => {
              if (p.notice === "no_copy") noCopy = true;
              job.progress((i + p.done / (p.total || 1)) / groups.length, group);
            },
          ).catch((error: unknown) => {
            throw stopped ? "cancelled" : error; // Do not ask for a password after a cancel.
          });
        })));
      } catch (error) {
        failures.push({ files: group, code: toCode(error) });
      }
    }
    await backend.setBusy(false, failures.length > 0).catch(console.error);
    return { outputs, failures, noCopy };
  }

  return {
    done: all(),
    cancel() {
      stopped = true;
      void backend.cancel(id);
    },
  };
}
