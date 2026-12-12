import { type Json } from "#client/wire";
export interface Spec {
    kind: "object" | "map" | "list" | "value";
    text?: string[];
    children?: string[];
    readonly?: boolean;
    schema?: string;
}
export interface Shape {
    id: string;
    nodes: Record<string, Spec>;
    /** Relative pointers in the node's own fields, for both full and windowed values. */
    textPositions?(path: string, value: Json): readonly string[];
}
export declare function textPositions(shape: Shape, path: string, value: Json): readonly string[];
export declare function spec(shape: Shape, path: string): Spec | undefined;
export declare function child(p: string, k: string): string;
export declare function tokens(p: string): string[];
