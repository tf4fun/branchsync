import type { Evidence, Outcome } from "#client/outcome";
import type { Dict } from "#client/wire";
export declare function randomId(): string;
export declare function write(base: string, target: string, w: {
    id: string;
    expect: string;
    kind: string;
    args: Dict;
}): Promise<{
    op: string;
}>;
export declare function action(base: string, target: string, name: string, args: Dict & {
    expect: string;
}): Promise<{
    ok: true;
}>;
export declare function resolve(base: string, target: string, { id, expect, instance, at }: Evidence): Promise<Outcome<Dict>>;
