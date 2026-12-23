export type RowKind = "context" | "addition" | "deletion";
export type Row = Readonly<{
  id: number;
  kind: RowKind;
  oldLine: number | null;
  newLine: number | null;
  text: string;
}>;
export type File = Readonly<{
  id: number;
  path: string;
  status: string;
  rows: readonly Row[];
  binary?: boolean;
}>;

export const SMALL_PATH = 'src/<b>literal</b>&"quotes".ts';
export const LITERAL_TEXT = '<em>literal markup</em> & "quotes"\r\n';
export const LARGE_ROWS = 4096;
export const FILE_COUNT = 96;

function rows(count: number, special = false): Row[] {
  let oldLine = 0;
  let newLine = 0;
  return Array.from({ length: count }, (_, id) => {
    const kind = id % 4 === 1 ? "deletion" : id % 4 === 2 ? "addition" : "context";
    return {
      id,
      kind,
      oldLine: kind === "addition" ? null : ++oldLine,
      newLine: kind === "deletion" ? null : ++newLine,
      text: special && id === 2 ? LITERAL_TEXT : `const fixture_${id} = ${id};\n`,
    };
  });
}

const small = rows(32, true);
const large = rows(LARGE_ROWS);
export const files: readonly File[] = [
  { id: 0, path: SMALL_PATH, status: "Modified", rows: small },
  { id: 1, path: "src/large-fixture.ts", status: "Modified", rows: large },
  { id: 2, path: "assets/fixture.bin", status: "Added", rows: [], binary: true },
  ...Array.from({ length: FILE_COUNT - 3 }, (_, i) => ({
    id: i + 3,
    path: `src/fixture-${i + 3}.ts`,
    status: "Modified",
    rows: small,
  })),
];

export function visibleRows(file: File, showContext: boolean): readonly Row[] {
  return showContext ? file.rows : file.rows.filter(row => row.kind !== "context");
}

export const lineNumber = (value: number | null) => value === null ? "" : String(value);
export const marker = (kind: RowKind) => kind === "addition" ? "+" : kind === "deletion" ? "−" : "";
