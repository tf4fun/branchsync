import { type Shape } from "#client/shape";
import { type Json } from "#client/wire";
export declare const L = 4096;
export declare function segments(b: Uint8Array): Generator<Uint8Array<ArrayBufferLike>, void, unknown>;
export declare function textHash(v: Json): Promise<Uint8Array<ArrayBuffer>>;
export declare function treeHash(shape: Shape, path: string, doc: Json): Promise<Uint8Array>;
