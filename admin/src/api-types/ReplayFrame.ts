export type ReplayFrame = { attempt: number, step: number, provider: string, model: string, input: string, output: string, actions: Array<string>, receipts: Array<string>, comparable: boolean, };
