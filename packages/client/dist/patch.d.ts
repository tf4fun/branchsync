import { type Shape } from "#client/shape";
import { type Json, type Op } from "#client/wire";
export declare function trim(s: string, n: number): string;
export declare function get(root: Json, p: string): Json;
export declare function mapText(shape: Shape, path: string, value: Json, transform: (text: Json) => Promise<Json>): Promise<Json>;
export declare function patch(doc: Json, ops: Op[]): Json;
