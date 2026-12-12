import { type Json } from "#client/wire";
export declare const utf8: TextEncoder;
export declare function jcs(v: Json): string;
export declare function b64(b: Uint8Array): string;
export declare function un64(s: string): Uint8Array<ArrayBuffer>;
export declare function wireHash(b: Uint8Array): string;
export declare function sha(...parts: (string | Uint8Array)[]): Promise<Uint8Array<ArrayBuffer>>;
