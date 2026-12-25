export type ItemNavegacion = {
    id: string;
    etiqueta: string;
    permiso: string | null;
    grupo: string;
    icono: string;
};

export const items: ItemNavegacion[] = [
    { id: 'inicio', etiqueta: 'Inicio', permiso: null, grupo: 'General', icono: 'inicio' },
    { id: 'expedientes', etiqueta: 'Expedientes', permiso: 'expedientes:leer', grupo: 'General', icono: 'carpeta' },
    { id: 'pa', etiqueta: 'P.A.', permiso: 'pa:leer', grupo: 'General', icono: 'persona' },
    { id: 'darfes', etiqueta: 'DARFES', permiso: 'darfes:leer', grupo: 'General', icono: 'documento' },
    { id: 'fuds', etiqueta: 'FUDs', permiso: 'fud:leer', grupo: 'General', icono: 'documento' },
    { id: 'pedidos', etiqueta: 'Mis pedidos', permiso: 'pedidos:leer', grupo: 'Operación', icono: 'lista' },
    { id: 'asignaciones', etiqueta: 'Asignaciones', permiso: 'pedidos:asignar', grupo: 'Operación', icono: 'transferir' },
    { id: 'almacen', etiqueta: 'Almacén', permiso: 'pedidos:preparar', grupo: 'Operación', icono: 'caja' },
    { id: 'entregas', etiqueta: 'Entregas', permiso: 'entregas:confirmar', grupo: 'Operación', icono: 'entrega' },
    { id: 'custodias', etiqueta: 'Mis custodias', permiso: 'expedientes:leer', grupo: 'Operación', icono: 'candado' },
    { id: 'devoluciones', etiqueta: 'Devoluciones', permiso: 'devoluciones:confirmar', grupo: 'Operación', icono: 'devolver' },
    { id: 'reportes', etiqueta: 'Reportes', permiso: 'reportes:leer', grupo: 'Análisis', icono: 'reportes' },
    { id: 'admin', etiqueta: 'Administración', permiso: 'admin:usuarios', grupo: 'Sistema', icono: 'usuarios' },
    { id: 'configuracion', etiqueta: 'Configuración', permiso: 'admin:integraciones', grupo: 'Sistema', icono: 'ajustes' }
];

export const grupos = ['General', 'Operación', 'Análisis', 'Sistema'];
