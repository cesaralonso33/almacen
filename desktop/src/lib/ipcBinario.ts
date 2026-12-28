import { invoke } from '@tauri-apps/api/core';

export type RespuestaBinaria<TMeta = unknown> = {
    meta: TMeta;
    bytes: Uint8Array<ArrayBuffer>;
};

export function empaquetar(meta: unknown, bytes: Uint8Array): Uint8Array<ArrayBuffer> {
    const metaBytes = new TextEncoder().encode(JSON.stringify(meta));
    const salida = new Uint8Array(4 + metaBytes.length + bytes.length);
    new DataView(salida.buffer).setUint32(0, metaBytes.length, false);
    salida.set(metaBytes, 4);
    salida.set(bytes, 4 + metaBytes.length);
    return salida;
}

async function invocar<T>(cmd: string, args?: unknown): Promise<T> {
    try {
        return await invoke<T>(cmd, args as Parameters<typeof invoke>[1]);
    } catch (error) {
        if (String(error).startsWith('SESION_EXPIRADA')) {
            window.dispatchEvent(new Event('sesion-expirada'));
        }
        throw error;
    }
}

export async function invokeBinario<TMeta = unknown>(
    cmd: string,
    meta: unknown,
    bytes: Uint8Array
): Promise<TMeta> {
    return invocar<TMeta>(cmd, empaquetar(meta, bytes));
}

export async function invokeRecibirBinario<TMeta = unknown>(
    cmd: string,
    args?: Record<string, unknown>
): Promise<RespuestaBinaria<TMeta>> {
    const buffer = await invocar<ArrayBuffer>(cmd, args);
    if (!(buffer instanceof ArrayBuffer) || buffer.byteLength < 4) {
        throw new Error('Respuesta binaria inválida');
    }
    const largoMeta = new DataView(buffer).getUint32(0, false);
    if (4 + largoMeta > buffer.byteLength) {
        throw new Error('Respuesta binaria inválida');
    }
    const meta = JSON.parse(
        new TextDecoder().decode(new Uint8Array(buffer, 4, largoMeta))
    ) as TMeta;
    return { meta, bytes: new Uint8Array(buffer, 4 + largoMeta) };
}
