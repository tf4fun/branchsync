export type Json = null | boolean | number | string | Json[] | Dict;
export interface Dict {
    [key: string]: Json;
}
export type Op = {
    path: string;
} & ({
    op: "set";
    value: Json;
} | {
    op: "remove";
} | {
    op: "trim";
    count: number;
} | {
    op: "append";
    text: string;
} | {
    op: "append";
    values: Json[];
});
export type Node = {
    same: true;
} | {
    v: Json;
} | ({
    c: Record<string, Node>;
} & ({
    o: Dict;
    k: string[];
} | {
    l: number;
} | {
    m: string[];
}));
export type Check = {
    path: string;
    at: number;
    hash: string;
};
export type Change = {
    path: string;
} & ({
    snapshot: {
        base: number | null;
        at: number;
        hash: string;
        node: Node;
    };
} | {
    from: number;
    ops: Op[];
} | {
    end: {
        reason: string;
        final: boolean;
    };
});
export type Profile = "strict" | "stream";
export interface Event {
    protocol?: string;
    schema?: string;
    instance?: string;
    rev: number;
    limits?: {
        profile: Profile;
        segmentBytes: number;
        maxEvent: number;
        checkMs: number;
        quietMs: number;
        heartbeatMs: number;
        outcomeDepth: number;
    };
    changes?: Change[];
    check?: Check[];
    overflow?: {
        bytes: number;
        paths?: Check[];
        all?: true;
    };
}
export interface Query {
    follow: string[];
    window?: Record<string, number>;
    have?: Record<string, number>;
    hash?: Record<string, string>;
    instance?: string;
    profile?: Profile;
    checkMs?: number;
    quietMs?: number;
    maxEvent?: number;
    maxResponse?: number;
}
export declare function params(q: Query): URLSearchParams;
export declare function valid(ok: unknown, reason?: string): asserts ok;
export declare function uint(n: number): number;
