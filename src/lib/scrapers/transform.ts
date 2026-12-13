// Static ESM imports/exports rewritten onto the worker's require shim, so
// source-style providers (not just bundled CommonJS ones) load in the module
// worker. Relative imports are left alone and fail to resolve at load time,
// which surfaces as a named error in the picker and the test bench.
export function transformImports(source: string): string {
  let counter = 0;
  const exportedNames: string[] = [];
  let rewritten = source.replace(
    /(^|[;\n])[ \t]*import\s+([^'";]+?)\s+from\s+['"]([^'"]+)['"];?/gm,
    (_match, prefix: string, clause: string, spec: string) => {
      const quoted = JSON.stringify(spec);
      const lines: string[] = [];
      const named = clause.match(/\{([^}]*)\}/);
      const defPart = clause
        .replace(/\{[^}]*\}/, "")
        .replace(/,\s*$/, "")
        .replace(/^\s*,/, "")
        .trim();
      if (defPart) {
        if (defPart.startsWith("* as ")) {
          lines.push(`const ${defPart.slice(5).trim()} = globalThis.__duvyRequire(${quoted});`);
        } else {
          const temp = `__duvyImport${counter++}`;
          lines.push(`const ${temp} = globalThis.__duvyRequire(${quoted});`);
          lines.push(
            `const ${defPart} = ${temp} && ${temp}.__esModule ? ${temp}.default : (${temp}.default ?? ${temp});`,
          );
        }
      }
      if (named) {
        const inner = named[1]
          .split(",")
          .map((part) => part.trim())
          .filter(Boolean)
          .map((part) => {
            const alias = part.split(/\s+as\s+/);
            return alias.length > 1 ? `${alias[0].trim()}: ${alias[1].trim()}` : alias[0].trim();
          })
          .join(", ");
        if (inner) lines.push(`const { ${inner} } = globalThis.__duvyRequire(${quoted});`);
      }
      return prefix + lines.join("\n");
    },
  );
  rewritten = rewritten.replace(
    /(^|[;\n])[ \t]*import\s+['"]([^'"]+)['"];?/gm,
    (_m, prefix: string, spec: string) => `${prefix}globalThis.__duvyRequire(${JSON.stringify(spec)});`,
  );
  rewritten = rewritten.replace(
    /(^|[;\n])[ \t]*export\s+(async\s+function|function|const|let|var|class)\s+([A-Za-z_$][\w$]*)/gm,
    (_m, prefix: string, kind: string, name: string) => {
      exportedNames.push(name);
      return `${prefix}${kind} ${name}`;
    },
  );
  rewritten = rewritten.replace(
    /(^|[;\n])[ \t]*export\s+default\s+([^\n;]+);?/gm,
    (_m, prefix: string, value: string) =>
      `${prefix}globalThis.__duvyRegisterExport("default", ${value.trim()});`,
  );
  rewritten = rewritten.replace(
    /(^|[;\n])[ \t]*export\s*\{([^}]*)\};?/gm,
    (_m, prefix: string, inner: string) =>
      prefix +
      inner
        .split(",")
        .map((part) => part.trim())
        .filter(Boolean)
        .map((part) => {
          const alias = part.split(/\s+as\s+/);
          const local = alias[0].trim();
          const exported = (alias[1] ?? alias[0]).trim();
          return `globalThis.__duvyRegisterExport(${JSON.stringify(exported)}, ${local});`;
        })
        .join("\n"),
  );
  if (exportedNames.length) {
    rewritten +=
      "\n" +
      exportedNames
        .map((name) => `globalThis.__duvyRegisterExport(${JSON.stringify(name)}, ${name});`)
        .join("\n");
  }
  return rewritten;
}
