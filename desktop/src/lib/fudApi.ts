import { invoke } from '@tauri-apps/api/core';

/// Llama al módulo FUD ejecutado en el escritorio Tauri (conexión directa a PostgreSQL).
export async function fudApi<T = any>(
    metodo: 'GET' | 'POST' | 'PUT' | 'DELETE',
    ruta: string,
    cuerpo?: unknown
): Promise<T> {
    try {
        return await invoke<T>('fud_peticion', { metodo, ruta, cuerpo: cuerpo ?? null });
    } catch (error) {
        const texto = String(error);
        if (texto.startsWith('SESION_EXPIRADA')) {
            window.dispatchEvent(new Event('sesion-expirada'));
        }
        throw error;
    }
}
