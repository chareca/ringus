// The command name of a ring, for the command line: `ringus ring listo-para-mandar`.
// The rule is the same in Rust. src/command-cases.json has the cases that the two sides test.

const MAX = 40;

/**
 * The command name that follows a ring name: lowercase, accents removed (NFD), each group of other characters becomes one "-",
 * no "-" or "_" at the start, a maximum of 40 characters, no "-" at the end. A name without such characters gives "ring".
 */
export function commandOf(name: string) {
  const plain = name.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
  const command = plain.replace(/[^a-z0-9_]+/g, "-").replace(/^[-_]+/, "").slice(0, MAX);
  return command.replace(/-+$/, "") || "ring";
}

/** A command name that the command line accepts: a-z, digits, "-" and "_", 1 to 40 characters, starts with a letter or a digit. */
export const validCommand = (command: string) => /^[a-z0-9][a-z0-9_-]{0,39}$/.test(command);
