<script lang="ts">
    import { onMount, tick } from 'svelte';
    import { invoke } from '@tauri-apps/api/core';
    import { api } from '../api';
    import { app } from '../estado.svelte';
    import Modal from '../Modal.svelte';
    import Paginacion from '../Paginacion.svelte';
    import { totalPaginas } from '../paginacion';

    const TAMANO = 25;
    const ESTATUS = ['PENDIENTE', 'INCOMPLETO', 'COMPLETO'];
    const TIPOS = [
        'CANASTA',
        'REEMBOLSO',
        'APOYO PARA VIÁTICOS',
        'MEDICAMENTO',
        'OTRAS AYUDAS',
        'VIATICOS',
        'AYUDAS EN MATERIA DE SALUD',
        'GASTOS DE TRASLADO, HOSPEDAJE (VIATICOS)',
        'GASTOS FUNERARIOS'
    ];
    const CAMPOS_DOCUMENTO = [
        { clave: 'CURP', etiqueta: 'CURP' },
        { clave: 'RFC', etiqueta: 'RFC' },
        { clave: 'REGISTRO', etiqueta: 'Registro' },
        { clave: 'IDENTIFICACION', etiqueta: 'Identificación' },
        { clave: 'ESTADO_CUENTA', etiqueta: 'Estado de cuenta' },
        { clave: 'DEPOSITO', etiqueta: 'Depósito' },
        { clave: 'ESCRITO_LIBRE', etiqueta: 'Escrito libre' }
    ];

    const COLUMNAS = [
        { clave: 'numero_darfe', etiqueta: 'No. DARFE' },
        { clave: 'folio_formato', etiqueta: 'Folio' },
        { clave: 'fecha', etiqueta: 'Fecha' },
        { clave: 'nombre', etiqueta: 'Nombre' },
        { clave: 'expediente', etiqueta: 'Número de expediente' },
        { clave: 'descripcion', etiqueta: 'Descripción' },
        { clave: 'monto', etiqueta: 'Monto' },
        { clave: 'numero_cuenta', etiqueta: 'Número de cuenta' },
        { clave: 'tipo', etiqueta: 'Tipo' },
        { clave: 'banco', etiqueta: 'Banco' },
        { clave: 'estatus', etiqueta: 'Estatus' },
        { clave: 'documentos', etiqueta: 'Documentos' }
    ] as const;

    type ClaveColumna = (typeof COLUMNAS)[number]['clave'];

    const PESTANAS_FORM = [
        { clave: 'generales', etiqueta: 'Datos generales' },
        { clave: 'pago', etiqueta: 'Pago' },
        { clave: 'contacto', etiqueta: 'Contacto' },
        { clave: 'documentos', etiqueta: 'Documentos' },
        { clave: 'campos', etiqueta: 'Campos adicionales' }
    ] as const;

    type PestanaForm = (typeof PESTANAS_FORM)[number]['clave'];

    const LIMITE_ARCHIVO = 8 * 1024 * 1024;
    const PESTANAS_POR_CAMPO: Record<string, PestanaForm> = {
        numero_darfe: 'generales',
        fecha: 'generales',
        tipo: 'generales',
        estatus: 'generales',
        nombre: 'generales',
        monto: 'pago',
        expediente: 'contacto',
        correo: 'contacto'
    };

    const COLUMNAS_PREDETERMINADAS: Record<ClaveColumna, boolean> = {
        numero_darfe: true,
        folio_formato: true,
        fecha: true,
        nombre: true,
        expediente: true,
        descripcion: true,
        monto: true,
        numero_cuenta: true,
        tipo: true,
        banco: true,
        estatus: true,
        documentos: true
    };

    type CampoExtra = { nombre: string; valor: string };
    type Archivos = Record<string, File | null>;

    let registros = $state<any[]>([]);
    let total = $state(0);
    let pagina = $state(1);
    let pestana = $state<'registros' | 'reportes'>('registros');
    let avanzado = $state(false);
    let cargando = $state(false);
    let cargandoReportes = $state(false);
    let filtros = $state({
        buscar: '',
        fecha_desde: '',
        fecha_hasta: '',
        estatus: '',
        banco: '',
        tipo: ''
    });
    let reportes = $state<any>(null);
    let modal = $state(false);
    let editandoId = $state<string | null>(null);
    let guardando = $state(false);
    let errorFormulario = $state('');
    let documentosExistentes = $state<string[]>([]);
    let archivos = $state<Archivos>(vacioArchivos());
    let vistaDocumento = $state<{
        id: string;
        campo: string;
        nombre: string;
        mime: string;
        url: string;
    } | null>(null);
    let folioFormulario = $state('');
    let folioAsignado = $state('');
    let guardandoFolio = $state(false);
    let quitandoFolio = $state(false);
    let pestanaForm = $state<PestanaForm>('generales');
    const ocupadoFormulario = $derived(guardando || guardandoFolio || quitandoFolio);
    let consultandoExpediente = $state(false);
    let avisoConsulta = $state('');
    let paperlessId = $state('');
    let paperlessCampo = $state('CURP');
    let importandoPaperless = $state(false);
    let leyendoDeposito = $state(false);
    let avisoDeposito = $state('');
    let auditoriaAbierta = $state(false);
    let auditoriaCargando = $state(false);
    let auditoriaError = $state('');
    let auditoriaDarfe = $state<{ id: string; numero_darfe: string } | null>(null);
    let auditoriaEventos = $state<any[]>([]);
    let columnas = $state<Record<ClaveColumna, boolean>>({ ...COLUMNAS_PREDETERMINADAS });
    let menuColumnas = $state(false);
    let menuColumnasEl = $state<HTMLDivElement | undefined>(undefined);
    let secuenciaLista = 0;
    let secuenciaReportes = 0;
    let demoraBusqueda: ReturnType<typeof setTimeout> | undefined;
    let arrastrando = $state<string | null>(null);
    let erroresFormulario = $state<Record<string, string>>({});
    let versionArchivos = $state(0);
    let errorFolio = $state('');
    let form = $state({
        numero_darfe: '',
        fecha: fechaHoy(),
        nombre: '',
        expediente: '',
        registro: '',
        banco: '',
        curp: '',
        rfc: '',
        telefono: '',
        correo: '',
        descripcion: '',
        monto: '',
        numero_cuenta: '',
        tipo: 'REEMBOLSO',
        estatus: 'PENDIENTE',
        campos_extra: [] as CampoExtra[]
    });

    const paginas = $derived(totalPaginas(total, TAMANO));
    const columnasVisibles = $derived(
        COLUMNAS.filter((columna) => columnas[columna.clave]).length
    );
    const filtrosAvanzados = $derived(
        [filtros.fecha_desde, filtros.fecha_hasta, filtros.estatus, filtros.banco, filtros.tipo].filter(
            (valor) => Boolean(valor)
        ).length
    );
    const maxPorBanco = $derived(
        Math.max(
            1,
            ...(reportes?.por_banco ?? []).map((item: any) => Number(item.total) || 0)
        )
    );
    const maxDocumentos = $derived(
        Math.max(1, ...pares(reportes?.documentos).map((item) => item.total || 0))
    );
    const reportesEstatus = $derived(
        ESTATUS.map((estatus) => ({
            estatus,
            total: Number(reportes?.por_estatus?.[estatus] ?? 0)
        }))
    );
    const reportesPorTipo = $derived(
        pares(reportes?.por_tipo).sort((a, b) => b.total - a.total)
    );
    const maxPorTipo = $derived(
        Math.max(1, ...reportesPorTipo.map((item) => Number(item.total) || 0))
    );
    const reportesPorMes = $derived(
        (Array.isArray(reportes?.por_mes) ? (reportes.por_mes as any[]) : []).map((item: any) => ({
            clave: etiquetaMes(String(item.clave ?? '')),
            total: Number(item.total) || 0
        }))
    );
    const maxPorMes = $derived(
        Math.max(1, ...reportesPorMes.map((item: { total: number }) => item.total || 0))
    );
    const documentosNuevos = $derived(
        CAMPOS_DOCUMENTO.filter((campo) => Boolean(archivos[campo.clave])).length
    );
    const rangoFechasInvalido = $derived(
        Boolean(filtros.fecha_desde && filtros.fecha_hasta && filtros.fecha_desde > filtros.fecha_hasta)
    );
    const filtrosActivos = $derived.by(() => {
        const activos: Array<{ clave: keyof typeof filtros; etiqueta: string; valor: string }> = [];
        if (filtros.buscar.trim()) {
            activos.push({ clave: 'buscar', etiqueta: 'Búsqueda', valor: filtros.buscar.trim() });
        }
        if (filtros.fecha_desde) {
            activos.push({
                clave: 'fecha_desde',
                etiqueta: 'Desde',
                valor: fechaVisible(filtros.fecha_desde)
            });
        }
        if (filtros.fecha_hasta) {
            activos.push({
                clave: 'fecha_hasta',
                etiqueta: 'Hasta',
                valor: fechaVisible(filtros.fecha_hasta)
            });
        }
        if (filtros.estatus) {
            activos.push({ clave: 'estatus', etiqueta: 'Estatus', valor: filtros.estatus });
        }
        if (filtros.banco.trim()) {
            activos.push({ clave: 'banco', etiqueta: 'Banco', valor: filtros.banco.trim() });
        }
        if (filtros.tipo) {
            activos.push({ clave: 'tipo', etiqueta: 'Tipo', valor: filtros.tipo });
        }
        return activos;
    });
    const pestanasConError = $derived(
        new Set(Object.keys(erroresFormulario).map((clave) => clavePestanaError(clave)))
    );

    onMount(() => {
        cargarColumnas();
        cargar();
        return () => {
            if (demoraBusqueda) clearTimeout(demoraBusqueda);
        };
    });

    function fechaHoy(): string {
        const hoy = new Date();
        return `${hoy.getFullYear()}-${String(hoy.getMonth() + 1).padStart(2, '0')}-${String(
            hoy.getDate()
        ).padStart(2, '0')}`;
    }

    function mayusculas(valor: unknown): string {
        return valor === null || valor === undefined ? '' : String(valor).toUpperCase();
    }

    function vacioArchivos(): Archivos {
        return Object.fromEntries(CAMPOS_DOCUMENTO.map((campo) => [campo.clave, null]));
    }

    function parametros(): string {
        const params = new URLSearchParams();
        for (const [clave, valor] of Object.entries(filtros)) {
            if (String(valor).trim()) params.set(clave, String(valor).trim());
        }
        params.set('pagina', String(pagina));
        params.set('tamano', String(TAMANO));
        return params.toString();
    }

    function activarPestana(valor: 'registros' | 'reportes') {
        pestana = valor;
        if (valor === 'reportes') cargarReportes();
        else cargar();
    }

    function moverPestana(evento: KeyboardEvent, indice: number) {
        const claves: Array<'registros' | 'reportes'> = ['registros', 'reportes'];
        let destino = indice;
        if (evento.key === 'ArrowRight') destino = (indice + 1) % claves.length;
        else if (evento.key === 'ArrowLeft') destino = (indice - 1 + claves.length) % claves.length;
        else if (evento.key === 'Home') destino = 0;
        else if (evento.key === 'End') destino = claves.length - 1;
        else return;
        evento.preventDefault();
        activarPestana(claves[destino]);
        document.getElementById(`tab-darfes-${claves[destino]}`)?.focus();
    }

    function moverPestanaForm(evento: KeyboardEvent, indice: number) {
        let destino = indice;
        if (evento.key === 'ArrowRight') destino = (indice + 1) % PESTANAS_FORM.length;
        else if (evento.key === 'ArrowLeft') {
            destino = (indice - 1 + PESTANAS_FORM.length) % PESTANAS_FORM.length;
        } else if (evento.key === 'Home') destino = 0;
        else if (evento.key === 'End') destino = PESTANAS_FORM.length - 1;
        else return;
        evento.preventDefault();
        pestanaForm = PESTANAS_FORM[destino].clave;
        document.getElementById(`tab-${PESTANAS_FORM[destino].clave}`)?.focus();
    }

    async function cargar() {
        if (pestana === 'reportes') {
            await cargarReportes();
            return;
        }
        const secuencia = ++secuenciaLista;
        cargando = true;
        try {
            const respuesta = await api<{ darfes: any[]; total: number }>(
                'GET',
                `/api/v1/darfes?${parametros()}`
            );
            if (secuencia !== secuenciaLista) return;
            registros = respuesta.darfes;
            total = respuesta.total;
        } catch (fallo) {
            if (secuencia !== secuenciaLista) return;
            app.avisar(String(fallo), 'error');
        } finally {
            if (secuencia === secuenciaLista) cargando = false;
        }
    }

    async function cargarReportes() {
        const secuencia = ++secuenciaReportes;
        cargandoReportes = true;
        try {
            const respuesta = await api('GET', '/api/v1/darfes/reportes');
            if (secuencia !== secuenciaReportes) return;
            reportes = respuesta;
        } catch (fallo) {
            if (secuencia !== secuenciaReportes) return;
            app.avisar(String(fallo), 'error');
        } finally {
            if (secuencia === secuenciaReportes) cargandoReportes = false;
        }
    }

    function alCambiarBusqueda() {
        if (demoraBusqueda) clearTimeout(demoraBusqueda);
        demoraBusqueda = setTimeout(() => {
            demoraBusqueda = undefined;
            if (!rangoFechasInvalido) buscar();
        }, 350);
    }

    function buscar() {
        if (demoraBusqueda) {
            clearTimeout(demoraBusqueda);
            demoraBusqueda = undefined;
        }
        if (rangoFechasInvalido) {
            app.avisar('La fecha desde no puede ser posterior a la fecha hasta', 'error');
            return;
        }
        pagina = 1;
        cargar();
    }

    function limpiarFiltros() {
        if (demoraBusqueda) {
            clearTimeout(demoraBusqueda);
            demoraBusqueda = undefined;
        }
        filtros = { buscar: '', fecha_desde: '', fecha_hasta: '', estatus: '', banco: '', tipo: '' };
        pagina = 1;
        cargar();
    }

    function quitarFiltro(clave: keyof typeof filtros) {
        filtros = { ...filtros, [clave]: '' };
        buscar();
    }

    function limpiarBusqueda() {
        filtros = { ...filtros, buscar: '' };
        buscar();
    }

    function limpiarErrores() {
        erroresFormulario = {};
        errorFolio = '';
        arrastrando = null;
        versionArchivos++;
    }

    function limpiarError(clave: string) {
        if (!erroresFormulario[clave]) return;
        const copia = { ...erroresFormulario };
        delete copia[clave];
        erroresFormulario = copia;
    }

    function clavePestanaError(clave: string): PestanaForm {
        if (clave.startsWith('doc_')) return 'documentos';
        if (clave.startsWith('campo_') || clave === 'campos_extra') return 'campos';
        return PESTANAS_POR_CAMPO[clave] ?? 'generales';
    }

    function idCampoError(clave: string): string {
        if (clave.startsWith('campo_')) {
            const [, indice, sub] = clave.split('_');
            return `darfe-campo-${indice}-${sub}`;
        }
        if (clave.startsWith('doc_')) return `darfe-doc-${clave.slice(4)}`;
        return `darfe-${clave}`;
    }

    function validarArchivo(archivo: File): string {
        if (archivo.size === 0) return 'El archivo está vacío.';
        if (archivo.size > LIMITE_ARCHIVO) return 'El archivo supera el límite de 8 MB.';
        const tipo = archivo.type.toLowerCase();
        const extension = archivo.name.split('.').pop()?.toLowerCase() ?? '';
        const imagenes = ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp', 'tif', 'tiff'];
        const permitido = tipo
            ? tipo === 'application/pdf' || tipo.startsWith('image/')
            : extension === 'pdf' || imagenes.includes(extension);
        return permitido ? '' : 'Solo se permiten archivos PDF o imágenes.';
    }

    function validarFormulario(): Record<string, string> {
        const errores: Record<string, string> = {};
        const numero = mayusculas(form.numero_darfe).trim();
        if (!numero) errores.numero_darfe = 'El número de DARFE es obligatorio.';
        else if (numero.length > 100) {
            errores.numero_darfe = 'El número de DARFE admite hasta 100 caracteres.';
        }
        if (!form.fecha || !/^\d{4}-\d{2}-\d{2}$/.test(form.fecha)) {
            errores.fecha = 'Selecciona una fecha válida.';
        }
        if (!TIPOS.includes(form.tipo)) errores.tipo = 'Selecciona un tipo de apoyo.';
        if (!ESTATUS.includes(form.estatus)) errores.estatus = 'Selecciona un estatus.';
        if (!mayusculas(form.nombre).trim()) errores.nombre = 'El nombre es obligatorio.';
        if (!String(form.monto ?? '').trim()) {
            errores.monto = 'Captura el monto.';
        } else {
            const monto = Number(form.monto);
            if (!Number.isFinite(monto) || monto < 0 || monto > 1_000_000_000_000) {
                errores.monto = 'Captura un monto válido mayor o igual a 0.';
            }
        }
        const correo = mayusculas(form.correo).trim();
        if (
            correo &&
            (/\s/.test(correo) ||
                !correo.includes('@') ||
                correo.startsWith('@') ||
                correo.endsWith('@'))
        ) {
            errores.correo = 'Escribe un correo válido, por ejemplo persona@ejemplo.mx.';
        }
        const filas = form.campos_extra
            .map((campo, indice) => ({ campo, indice }))
            .filter(({ campo }) => Boolean(campo.nombre.trim() || campo.valor.trim()));
        if (filas.length > 30) {
            errores.campos_extra = 'Solo se permiten 30 campos adicionales.';
        }
        for (const { campo, indice } of filas) {
            if (!campo.nombre.trim()) {
                errores[`campo_${indice}_nombre`] = 'Indica el nombre del campo.';
            } else if (campo.nombre.trim().length > 80) {
                errores[`campo_${indice}_nombre`] = 'Máximo 80 caracteres.';
            }
            if (campo.valor.trim().length > 500) {
                errores[`campo_${indice}_valor`] = 'Máximo 500 caracteres.';
            }
        }
        for (const campo of CAMPOS_DOCUMENTO) {
            const archivo = archivos[campo.clave];
            if (!archivo) continue;
            const errorArchivo = validarArchivo(archivo);
            if (errorArchivo) errores[`doc_${campo.clave}`] = errorArchivo;
        }
        return errores;
    }

    async function enfocarPrimerError(errores: Record<string, string>) {
        const claves = Object.keys(errores);
        if (claves.length === 0) return;
        let elegido = claves[0];
        for (const pestana of PESTANAS_FORM) {
            const clave = claves.find((item) => clavePestanaError(item) === pestana.clave);
            if (clave) {
                pestanaForm = pestana.clave;
                elegido = clave;
                break;
            }
        }
        await tick();
        const elemento = document.getElementById(idCampoError(elegido));
        elemento?.focus();
        elemento?.scrollIntoView({ block: 'center' });
    }

    function abrirNuevo() {
        editandoId = null;
        folioFormulario = '';
        folioAsignado = '';
        pestanaForm = 'generales';
        avisoConsulta = '';
        avisoDeposito = '';
        paperlessId = '';
        documentosExistentes = [];
        archivos = vacioArchivos();
        limpiarErrores();
        form = {
            numero_darfe: '',
            fecha: fechaHoy(),
            nombre: '',
            expediente: '',
            registro: '',
            banco: '',
            curp: '',
            rfc: '',
            telefono: '',
            correo: '',
            descripcion: '',
            monto: '',
            numero_cuenta: '',
            tipo: 'REEMBOLSO',
            estatus: 'PENDIENTE',
            campos_extra: []
        };
        modal = true;
    }

    function duplicar() {
        editandoId = null;
        pestanaForm = 'generales';
        avisoConsulta = '';
        avisoDeposito = '';
        paperlessId = '';
        documentosExistentes = [];
        archivos = vacioArchivos();
        limpiarErrores();
        errorFormulario = '';
        form = { ...form, numero_darfe: '' };
    }

    function abrirEdicion(registro: any) {
        editandoId = registro.id;
        pestanaForm = 'generales';
        avisoConsulta = '';
        avisoDeposito = '';
        paperlessId = '';
        folioFormulario = registro.folio_formato ? String(registro.folio_formato) : '';
        folioAsignado = folioFormulario;
        documentosExistentes = Array.isArray(registro.documentos) ? registro.documentos : [];
        archivos = vacioArchivos();
        limpiarErrores();
        errorFormulario = '';
        form = {
            numero_darfe: mayusculas(registro.numero_darfe),
            fecha: registro.fecha,
            nombre: mayusculas(registro.nombre),
            expediente: mayusculas(registro.expediente),
            registro: mayusculas(registro.registro),
            banco: mayusculas(registro.banco),
            curp: mayusculas(registro.curp),
            rfc: mayusculas(registro.rfc),
            telefono: mayusculas(registro.telefono),
            correo: mayusculas(registro.correo),
            descripcion: mayusculas(registro.descripcion),
            monto: String(registro.monto ?? ''),
            numero_cuenta: mayusculas(registro.numero_cuenta),
            tipo: mayusculas(registro.tipo ?? 'REEMBOLSO'),
            estatus: mayusculas(registro.estatus),
            campos_extra: Array.isArray(registro.campos_extra)
                ? registro.campos_extra.map((campo: any) => ({
                      nombre: mayusculas(campo.nombre),
                      valor: mayusculas(campo.valor)
                  }))
                : []
        };
        modal = true;
    }

    async function abrirAuditoria(registro: any) {
        if (!app.esAdministrador()) return;
        auditoriaAbierta = true;
        auditoriaCargando = true;
        auditoriaError = '';
        auditoriaEventos = [];
        auditoriaDarfe = { id: registro.id, numero_darfe: registro.numero_darfe };
        try {
            const respuesta = await api<{
                darfe: { id: string; numero_darfe: string };
                eventos: any[];
            }>('GET', `/api/v1/darfes/${registro.id}/auditoria`);
            auditoriaDarfe = respuesta.darfe;
            auditoriaEventos = respuesta.eventos;
        } catch (fallo) {
            auditoriaError = String(fallo);
        } finally {
            auditoriaCargando = false;
        }
    }

    function cerrarAuditoria() {
        auditoriaAbierta = false;
        auditoriaEventos = [];
        auditoriaError = '';
        auditoriaDarfe = null;
    }

    const ETIQUETAS_CAMPO: Record<string, string> = {
        numero_darfe: 'No. DARFE',
        fecha: 'Fecha',
        nombre: 'Nombre',
        expediente: 'Número de expediente',
        registro: 'Registro',
        banco: 'Banco',
        curp: 'CURP',
        rfc: 'RFC',
        telefono: 'Teléfono',
        correo: 'Correo',
        descripcion: 'Descripción',
        monto: 'Monto',
        numero_cuenta: 'Número de cuenta',
        estatus: 'Estatus',
        campos_extra: 'Campos adicionales'
    };

    function etiquetaCampo(campo: string): string {
        return ETIQUETAS_CAMPO[campo] ?? campo.replaceAll('_', ' ');
    }

    function enmascarar(valor: string): string {
        if (!valor) return '—';
        if (valor.length <= 4) return '••••';
        return `••••${valor.slice(-4)}`;
    }

    function valorAuditoria(campo: string, valor: any): string {
        if (valor === null || valor === undefined || valor === '') return '—';
        if (campo === 'monto') {
            return `$${Number(valor ?? 0).toLocaleString('es-MX', { minimumFractionDigits: 2 })}`;
        }
        if (campo === 'fecha') return fechaVisible(String(valor));
        if (campo === 'campos_extra') {
            if (!Array.isArray(valor) || valor.length === 0) return '—';
            return valor
                .map((item: any) => `${item?.nombre ?? 'Campo'}: ${item?.valor ?? ''}`)
                .join(' · ');
        }
        if (campo === 'curp' || campo === 'rfc' || campo === 'numero_cuenta') {
            return enmascarar(String(valor));
        }
        if (Array.isArray(valor)) return valor.join(', ');
        if (typeof valor === 'object') return JSON.stringify(valor);
        return String(valor);
    }

    function camposEvento(evento: any): any[] {
        return Array.isArray(evento?.detalle?.campos) ? evento.detalle.campos : [];
    }

    function detalleCamposDisponible(evento: any): boolean {
        return Array.isArray(evento?.detalle?.campos);
    }

    function etiquetaAccion(accion: string): string {
        const etiquetas: Record<string, string> = {
            'darfes.crear': 'Creación',
            'darfes.crear_canasta': 'Creación de canasta',
            'darfes.editar': 'Edición',
            'darfes.eliminar': 'Eliminación',
            'darfes.documento.subir': 'Documento cargado',
            'darfes.documento.eliminar': 'Documento eliminado',
            'darfes.folio.editar': 'Folio modificado',
            'darfes.folio.quitar': 'Folio quitado',
            'darfes.formato': 'Recibo generado'
        };
        return etiquetas[accion] ?? accion.replaceAll('.', ' · ');
    }

    function resumenEvento(evento: any): string {
        const detalle = evento?.detalle ?? {};
        switch (evento?.accion) {
            case 'darfes.crear':
                return `DARFE ${detalle.numero_darfe ?? ''} creado`.trim();
            case 'darfes.crear_canasta':
                return `Canasta ${detalle.grupo ?? ''} creada`.trim();
            case 'darfes.editar': {
                const totalCampos = camposEvento(evento).length;
                return totalCampos === 0
                    ? 'Guardó sin cambios en los campos'
                    : `${totalCampos} campo${totalCampos === 1 ? '' : 's'} modificado${
                          totalCampos === 1 ? '' : 's'
                      }`;
            }
            case 'darfes.eliminar':
                return `DARFE ${detalle.numero_darfe ?? ''} eliminado`.trim();
            case 'darfes.documento.subir':
                return `Documento ${detalle.campo ?? ''} cargado`.trim();
            case 'darfes.documento.eliminar':
                return `Documento ${detalle.campo ?? ''} eliminado`.trim();
            case 'darfes.folio.editar':
                return detalle.anio
                    ? `Folio ${detalle.folio} del año ${detalle.anio}`
                    : `Folio ${detalle.folio ?? ''}`.trim();
            case 'darfes.folio.quitar':
                return detalle.folio
                    ? `Se quitó el folio ${detalle.folio}` +
                          (detalle.anio ? ` del año ${detalle.anio}` : '')
                    : 'Se quitó el folio del recibo';
            case 'darfes.formato':
                return detalle.folio
                    ? `Recibo generado con folio ${detalle.folio}`
                    : 'Recibo generado';
            default:
                return 'Evento registrado';
        }
    }

    function claseAccion(accion: string): string {
        if (accion === 'darfes.crear' || accion === 'darfes.crear_canasta') {
            return 'bg-emerald-500';
        }
        if (accion === 'darfes.eliminar' || accion === 'darfes.documento.eliminar') {
            return 'bg-rose-500';
        }
        if (accion === 'darfes.folio.quitar') return 'bg-rose-500';
        if (accion === 'darfes.editar') return 'bg-amber-500';
        if (accion === 'darfes.folio.editar') return 'bg-violet-500';
        if (accion === 'darfes.formato') return 'bg-sky-500';
        return 'bg-slate-400';
    }

    function fechaHoraAuditoria(valor: string): string {
        return new Date(valor).toLocaleString('es-MX');
    }

    function agregarCampo() {
        form.campos_extra = [...form.campos_extra, { nombre: '', valor: '' }];
    }

    function quitarCampo(indice: number) {
        form.campos_extra = form.campos_extra.filter((_, i) => i !== indice);
        erroresFormulario = Object.fromEntries(
            Object.entries(erroresFormulario).filter(([clave]) => !clave.startsWith('campo_'))
        );
    }

    function asignarArchivo(archivo: File | null, campo: string): boolean {
        versionArchivos++;
        if (!archivo) {
            archivos = { ...archivos, [campo]: null };
            limpiarError(`doc_${campo}`);
            return true;
        }
        const error = validarArchivo(archivo);
        if (error) {
            archivos = { ...archivos, [campo]: null };
            erroresFormulario = { ...erroresFormulario, [`doc_${campo}`]: error };
            app.avisar(error, 'error');
            return false;
        }
        archivos = { ...archivos, [campo]: archivo };
        limpiarError(`doc_${campo}`);
        return true;
    }

    function seleccionarArchivo(evento: Event, campo: string) {
        const entrada = evento.currentTarget as HTMLInputElement;
        asignarArchivo(entrada.files?.[0] ?? null, campo);
    }

    function soltarArchivo(evento: DragEvent, campo: string) {
        evento.preventDefault();
        arrastrando = null;
        const archivo = evento.dataTransfer?.files?.[0];
        if (archivo) asignarArchivo(archivo, campo);
    }

    function quitarArchivo(campo: string) {
        asignarArchivo(null, campo);
    }

    function leerBase64(archivo: File): Promise<string> {
        return new Promise((resolve, reject) => {
            const lector = new FileReader();
            lector.onload = () => resolve(String(lector.result).split(',')[1] ?? '');
            lector.onerror = () => reject(lector.error);
            lector.readAsDataURL(archivo);
        });
    }

    function textoDeposito(valor: unknown): string {
        return typeof valor === 'string' ? valor.trim() : '';
    }

    function aplicarDatosDeposito(datos: any) {
        const cargados: string[] = [];
        const ausentes: string[] = [];

        const nombre = textoDeposito(datos?.nombre);
        if (nombre) {
            form.nombre = mayusculas(nombre).slice(0, 200);
            cargados.push('Nombre del beneficiario');
        } else {
            ausentes.push('Nombre del beneficiario');
        }

        const cuenta = textoDeposito(datos?.numero_cuenta);
        if (cuenta) {
            form.numero_cuenta = mayusculas(cuenta).slice(0, 50);
            cargados.push('Cuenta/CLABE/Celular');
        } else {
            ausentes.push('Cuenta/CLABE/Celular');
        }

        const rfc = textoDeposito(datos?.rfc);
        if (rfc) {
            form.rfc = mayusculas(rfc).slice(0, 13);
            cargados.push('RFC del beneficiario');
        } else {
            ausentes.push('RFC del beneficiario');
        }

        const banco = textoDeposito(datos?.banco);
        if (banco) {
            form.banco = mayusculas(banco).slice(0, 120);
            cargados.push('Banco destino');
        } else {
            ausentes.push('Banco destino');
        }

        if (
            datos?.monto !== null &&
            datos?.monto !== undefined &&
            Number.isFinite(Number(datos.monto))
        ) {
            form.monto = String(datos.monto);
            cargados.push('Importe a transferir');
        } else {
            ausentes.push('Importe a transferir');
        }

        const fecha = textoDeposito(datos?.fecha).slice(0, 10);
        if (/^\d{4}-\d{2}-\d{2}$/.test(fecha)) {
            form.fecha = fecha;
            cargados.push('Fecha de aplicación');
        } else {
            ausentes.push('Fecha de aplicación');
        }

        const concepto = textoDeposito(datos?.concepto);
        let notaCanasta = '';
        if (concepto && form.tipo === 'CANASTA') {
            notaCanasta =
                ' El concepto no se copió porque el tipo CANASTA genera la descripción automáticamente.';
        } else if (concepto) {
            form.descripcion = mayusculas(concepto).slice(0, 500);
            cargados.push('Concepto de la transferencia');
        } else {
            ausentes.push('Concepto de la transferencia');
        }

        if (cargados.length === 0) {
            avisoDeposito = 'El PDF no contiene datos reconocibles del depósito.';
            app.avisar(avisoDeposito, 'error');
            return;
        }

        avisoDeposito = `Datos cargados: ${cargados.join(', ')}.${
            ausentes.length > 0 ? ` Sin dato en el PDF: ${ausentes.join(', ')}.` : ''
        }${notaCanasta}`;
        app.avisar('Datos del depósito cargados en el formulario');
    }

    async function leerDepositoArchivo(evento: Event) {
        const entrada = evento.currentTarget as HTMLInputElement;
        const archivo = entrada.files?.[0];
        if (!archivo) return;
        if (!app.esAdministrador()) {
            app.avisar('Solo el administrador puede leer el PDF del depósito', 'error');
            entrada.value = '';
            return;
        }
        leyendoDeposito = true;
        errorFormulario = '';
        avisoDeposito = '';
        archivos = { ...archivos, DEPOSITO: archivo };
        try {
            const datos = await api<any>('POST', '/api/v1/darfes/deposito/leer', {
                contenido_base64: await leerBase64(archivo)
            });
            aplicarDatosDeposito(datos);
        } catch (fallo) {
            archivos = { ...archivos, DEPOSITO: null };
            entrada.value = '';
            errorFormulario = `No se pudo leer el PDF del depósito: ${String(fallo)}`;
            app.avisar('No se pudo leer el PDF del depósito', 'error');
        } finally {
            leyendoDeposito = false;
            entrada.value = '';
        }
    }

    async function leerDepositoGuardado() {
        if (!editandoId || !app.esAdministrador()) return;
        leyendoDeposito = true;
        errorFormulario = '';
        avisoDeposito = '';
        try {
            const datos = await api<any>(
                'POST',
                `/api/v1/darfes/${editandoId}/deposito/leer`
            );
            aplicarDatosDeposito(datos);
        } catch (fallo) {
            errorFormulario = `No se pudo leer el documento de depósito: ${String(fallo)}`;
            app.avisar('No se pudo leer el documento de depósito', 'error');
        } finally {
            leyendoDeposito = false;
        }
    }

    async function persistir(): Promise<{ ids: string[]; depositoCoincide: boolean | null }> {
        const cuerpo = {
            numero_darfe: mayusculas(form.numero_darfe),
            fecha: form.fecha,
            nombre: mayusculas(form.nombre),
            expediente: normalizarExpediente(form.expediente),
            registro: mayusculas(form.registro),
            banco: mayusculas(form.banco),
            curp: mayusculas(form.curp),
            rfc: mayusculas(form.rfc),
            telefono: mayusculas(form.telefono),
            correo: mayusculas(form.correo),
            descripcion: mayusculas(form.descripcion),
            monto: Number(form.monto),
            numero_cuenta: mayusculas(form.numero_cuenta),
            tipo: mayusculas(form.tipo),
            estatus: mayusculas(form.estatus),
            campos_extra: form.campos_extra
                .filter((campo) => campo.nombre.trim() !== '' || campo.valor.trim() !== '')
                .map((campo) => ({
                    nombre: mayusculas(campo.nombre),
                    valor: mayusculas(campo.valor)
                }))
        };
        let ids: string[] = [];
        if (editandoId) {
            const respuesta = await api<any>('PUT', `/api/v1/darfes/${editandoId}`, cuerpo);
            ids = [respuesta.id];
        } else {
            const respuesta = await api<any>('POST', '/api/v1/darfes', cuerpo);
            ids = Array.isArray(respuesta.darfes)
                ? respuesta.darfes.map((item: any) => item.id)
                : [respuesta.id];
        }

        let depositoCoincide: boolean | null = null;
        for (const id of ids) {
            for (const campo of CAMPOS_DOCUMENTO) {
                const archivo = archivos[campo.clave];
                if (!archivo) continue;
                const resultado = await api<any>('POST', `/api/v1/darfes/${id}/documentos`, {
                    campo: campo.clave,
                    nombre: archivo.name,
                    mime: archivo.type || 'application/octet-stream',
                    contenido_base64: await leerBase64(archivo)
                });
                if (campo.clave === 'DEPOSITO') depositoCoincide = resultado.coincide;
            }
        }
        return { ids, depositoCoincide };
    }

    function cerrarModal() {
        if (ocupadoFormulario) return;
        modal = false;
    }

    async function guardar() {
        if (guardando || ocupadoFormulario) return;
        const errores = validarFormulario();
        if (Object.keys(errores).length > 0) {
            erroresFormulario = errores;
            errorFormulario = '';
            await enfocarPrimerError(errores);
            app.avisar('Revisa los campos marcados en el formulario', 'error');
            return;
        }
        erroresFormulario = {};
        guardando = true;
        errorFormulario = '';
        try {
            const { ids, depositoCoincide } = await persistir();

            if (ids.length > 1) {
                app.avisar(`${ids.length} canastas creadas`);
            } else {
                app.avisar(editandoId ? 'DARFE actualizado' : 'DARFE creado');
            }
            if (depositoCoincide === true) {
                app.avisar('Depósito verificado: los datos coinciden');
            } else if (depositoCoincide === false) {
                app.avisar('Depósito cargado, pero los datos no coinciden', 'error');
            }
            modal = false;
            pagina = 1;
            await cargar();
        } catch (fallo) {
            errorFormulario = String(fallo);
            app.avisar(errorFormulario, 'error');
        } finally {
            guardando = false;
        }
    }

    async function generarFormato() {
        if (guardando || ocupadoFormulario) return;
        const errores = validarFormulario();
        if (Object.keys(errores).length > 0) {
            erroresFormulario = errores;
            errorFormulario = '';
            await enfocarPrimerError(errores);
            app.avisar('Revisa los campos marcados antes de descargar el formato', 'error');
            return;
        }
        erroresFormulario = {};
        guardando = true;
        errorFormulario = '';
        try {
            const esNuevo = !editandoId;
            let id = editandoId;
            if (!id) {
                const { ids } = await persistir();
                id = ids[0] ?? null;
            }
            if (!id) throw new Error('No se pudo guardar el DARFE para generar el formato');

            const ruta = await invoke<string>('guardar_formato_darfe', { id });
            app.avisar(`Formato DOCX guardado en ${ruta}`);
            if (esNuevo) {
                modal = false;
                pagina = 1;
                await cargar();
            }
        } catch (fallo) {
            errorFormulario = String(fallo);
            app.avisar(errorFormulario, 'error');
        } finally {
            guardando = false;
        }
    }

    async function guardarFolio() {
        if (!editandoId || ocupadoFormulario) return;
        const folio = Number(folioFormulario);
        if (!Number.isInteger(folio) || folio <= 0) {
            errorFolio = 'El folio debe ser un número entero positivo.';
            document.getElementById('darfe-folio')?.focus();
            return;
        }
        errorFolio = '';
        guardandoFolio = true;
        errorFormulario = '';
        try {
            const actualizado = await api<any>('PUT', `/api/v1/darfes/${editandoId}/folio`, {
                folio
            });
            folioAsignado = String(actualizado.folio_formato ?? folio);
            folioFormulario = folioAsignado;
            app.avisar(`Folio ${folio} asignado`);
            await cargar();
        } catch (fallo) {
            errorFormulario = String(fallo);
        } finally {
            guardandoFolio = false;
        }
    }

    async function quitarFolio() {
        if (!editandoId || ocupadoFormulario) return;
        if (
            !confirm(
                `¿Quitar el folio ${folioAsignado} de este DARFE? La próxima descarga asignará un folio nuevo.`
            )
        ) {
            return;
        }
        quitandoFolio = true;
        errorFormulario = '';
        errorFolio = '';
        try {
            const actualizado = await api<any>('DELETE', `/api/v1/darfes/${editandoId}/folio`);
            folioAsignado = actualizado.folio_formato
                ? String(actualizado.folio_formato)
                : '';
            folioFormulario = folioAsignado;
            app.avisar('Folio quitado; el DARFE quedó sin folio');
            await cargar();
        } catch (fallo) {
            errorFormulario = String(fallo);
        } finally {
            quitandoFolio = false;
        }
    }

    async function eliminar(registro: any) {
        if (!confirm(`¿Eliminar el DARFE ${registro.numero_darfe}?`)) return;
        try {
            await api('DELETE', `/api/v1/darfes/${registro.id}`);
            app.avisar('DARFE eliminado');
            await cargar();
        } catch (fallo) {
            app.avisar(String(fallo), 'error');
        }
    }

    async function descargarDocumento(registro: any, campo: string) {
        try {
            const ruta = await invoke<string>('guardar_documento_darfe', {
                id: registro.id,
                campo
            });
            app.avisar(`Documento guardado en ${ruta}`);
        } catch (fallo) {
            app.avisar(String(fallo), 'error');
        }
    }

    async function verDocumento(registro: any, campo: string) {
        try {
            const documento = await invoke<{
                nombre: string;
                mime: string;
                contenido_base64: string;
            }>('ver_documento_darfe', { id: registro.id, campo });
            const binario = atob(documento.contenido_base64);
            const bytes = new Uint8Array(binario.length);
            for (let indice = 0; indice < binario.length; indice++) {
                bytes[indice] = binario.charCodeAt(indice);
            }
            const url = URL.createObjectURL(
                new Blob([bytes], { type: documento.mime || 'application/octet-stream' })
            );
            cerrarVista();
            vistaDocumento = {
                id: registro.id,
                campo,
                nombre: documento.nombre,
                mime: documento.mime,
                url
            };
        } catch (fallo) {
            app.avisar(String(fallo), 'error');
        }
    }

    function cerrarVista() {
        if (vistaDocumento) {
            URL.revokeObjectURL(vistaDocumento.url);
            vistaDocumento = null;
        }
    }

    async function exportar() {
        try {
            const consulta = new URLSearchParams();
            for (const [clave, valor] of Object.entries(filtros)) {
                if (String(valor).trim()) consulta.set(clave, String(valor).trim());
            }
            const ruta = await invoke<string>('guardar_exportacion_darfes', {
                consulta: consulta.toString() ? `?${consulta.toString()}` : ''
            });
            app.avisar(`Excel guardado en ${ruta}`);
        } catch (fallo) {
            app.avisar(String(fallo), 'error');
        }
    }

    function fechaVisible(fecha: string): string {
        return new Date(`${fecha}T00:00:00`).toLocaleDateString('es-MX');
    }

    function normalizarExpediente(valor: string): string {
        const texto = valor.trim().toUpperCase();
        const indice = texto.indexOf('/');
        if (indice <= 0) return texto;
        const prefijo = texto.slice(0, indice);
        if (prefijo.length >= 8) return texto;
        return `${prefijo.padStart(8, '0')}${texto.slice(indice)}`;
    }

    async function consultarExpediente() {
        const numero = normalizarExpediente(form.expediente);
        if (!numero) {
            erroresFormulario = {
                ...erroresFormulario,
                expediente: 'Captura el número de expediente para consultar.'
            };
            document.getElementById('darfe-expediente')?.focus();
            app.avisar('Capture el número de expediente', 'error');
            return;
        }
        limpiarError('expediente');
        form.expediente = numero;
        consultandoExpediente = true;
        avisoConsulta = '';
        try {
            const datos = await api<any>(
                'POST',
                '/api/v1/integraciones/expediente/consultar',
                { expediente: numero }
            );
            if (datos.nombre) form.nombre = mayusculas(datos.nombre);
            if (datos.correo) form.correo = mayusculas(datos.correo);
            if (datos.telefono) form.telefono = mayusculas(datos.telefono);
            if (datos.curp) form.curp = mayusculas(datos.curp);
            avisoConsulta = datos.curp
                ? 'Datos cargados desde la API'
                : 'Datos cargados; la API no devolvió CURP';
            app.avisar(avisoConsulta);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            consultandoExpediente = false;
        }
    }

    async function importarPaperless() {
        if (!editandoId) return;
        const documento = paperlessId.trim();
        if (!documento) {
            app.avisar('Capture el ID del documento de Paperless', 'error');
            return;
        }
        importandoPaperless = true;
        try {
            const resultado = await api<any>(
                'POST',
                `/api/v1/darfes/${editandoId}/paperless`,
                { documento_id: documento, campo: paperlessCampo }
            );
            if (!documentosExistentes.includes(resultado.campo)) {
                documentosExistentes = [...documentosExistentes, resultado.campo];
            }
            paperlessId = '';
            if (resultado.campo === 'DEPOSITO') {
                app.avisar(
                    resultado.coincide
                        ? 'Depósito importado; los datos coinciden'
                        : 'Depósito importado; los datos no coinciden',
                    resultado.coincide ? 'ok' : 'error'
                );
            } else {
                app.avisar(`Documento importado en ${resultado.campo}`);
            }
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            importandoPaperless = false;
        }
    }

    function alternarColumna(clave: ClaveColumna, visible: boolean) {
        if (!visible && columnasVisibles === 1) return;
        columnas = { ...columnas, [clave]: visible };
        guardarColumnas();
    }

    function claveColumnas(): string {
        return `darfes.columnas.${app.usuario?.usuario_id ?? 'anonimo'}`;
    }

    function cargarColumnas() {
        try {
            const guardado = window.localStorage.getItem(claveColumnas());
            if (!guardado) return;
            const valores = JSON.parse(guardado) as Record<string, unknown>;
            const siguiente = { ...COLUMNAS_PREDETERMINADAS };
            for (const columna of COLUMNAS) {
                if (typeof valores?.[columna.clave] === 'boolean') {
                    siguiente[columna.clave] = valores[columna.clave] as boolean;
                }
            }
            if (COLUMNAS.some((columna) => siguiente[columna.clave])) columnas = siguiente;
        } catch {
            /* el equipo no tiene preferencias guardadas o no hay almacenamiento local */
        }
    }

    function guardarColumnas() {
        try {
            window.localStorage.setItem(claveColumnas(), JSON.stringify(columnas));
        } catch {
            /* si el almacenamiento local no está disponible se conserva la selección en memoria */
        }
    }

    function cerrarMenuColumnas(evento: MouseEvent) {
        if (!menuColumnas) return;
        const destino = evento.target as Node | null;
        if (destino && menuColumnasEl?.contains(destino)) return;
        menuColumnas = false;
    }

    function alPresionarTecla(evento: KeyboardEvent) {
        if (evento.key !== 'Escape') return;
        if (menuColumnas) {
            menuColumnas = false;
            return;
        }
        if (avanzado) avanzado = false;
    }

    function claseEstatus(estatus: string): string {
        if (estatus === 'COMPLETO') return 'bg-emerald-50 text-emerald-700';
        if (estatus === 'INCOMPLETO') return 'bg-amber-50 text-amber-700';
        return 'bg-rose-50 text-rose-700';
    }

    function pares(valor: any): Array<{ clave: string; total: number }> {
        if (!valor || typeof valor !== 'object') return [];
        return Object.entries(valor).map(([clave, total]) => ({ clave, total: Number(total) }));
    }

    function anchoBarra(total: number, maximo: number): string {
        if (!total || total <= 0) return '0%';
        return `${Math.max(4, Math.round((total / maximo) * 100))}%`;
    }

    function etiquetaEstatus(estatus: string): string {
        if (estatus === 'COMPLETO') return 'Completos';
        if (estatus === 'INCOMPLETO') return 'Incompletos';
        return 'Pendientes';
    }

    function puntoEstatus(estatus: string): string {
        if (estatus === 'COMPLETO') return 'bg-emerald-500';
        if (estatus === 'INCOMPLETO') return 'bg-orange-500';
        return 'bg-amber-500';
    }

    function porcentaje(total: number, base: number): string {
        if (!base || base <= 0) return '0';
        const valor = (total / base) * 100;
        return valor >= 10 ? String(Math.round(valor)) : valor.toFixed(1);
    }

    function etiquetaMes(periodo: string): string {
        const [anio, mes] = periodo.split('-').map(Number);
        if (!anio || !mes) return periodo;
        const texto = new Date(anio, mes - 1, 1).toLocaleDateString('es-MX', {
            month: 'short',
            year: 'numeric'
        });
        return texto.charAt(0).toUpperCase() + texto.slice(1);
    }

    function etiquetaDocumento(clave: string): string {
        return (
            CAMPOS_DOCUMENTO.find((campo) => campo.clave === clave)?.etiqueta ??
            clave.replaceAll('_', ' ').toLowerCase()
        );
    }
</script>

<svelte:window onclick={cerrarMenuColumnas} onkeydown={alPresionarTecla} />

<div class="space-y-5">
    <header class="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
        <div class="min-w-0">
            <h2 class="text-lg font-semibold tracking-tight text-slate-900">DARFEs</h2>
            <p class="mt-0.5 text-sm text-slate-500" aria-live="polite">
                {#if pestana === 'registros'}
                    {total} {total === 1 ? 'registro' : 'registros'} · Apoyos, documentos y
                    comprobantes
                {:else}
                    Resumen e indicadores de los DARFEs
                {/if}
            </p>
        </div>
        <div class="flex flex-wrap items-center gap-2">
            <div
                class="inline-flex rounded-lg border border-slate-200 bg-white p-0.5"
                role="tablist"
                aria-label="Vista de DARFES"
            >
                <button
                    class="rounded-md px-3 py-1.5 text-xs font-medium transition {pestana ===
                    'registros'
                        ? 'bg-institucional-50 text-institucional-700'
                        : 'text-slate-500 hover:bg-slate-50 hover:text-slate-700'}"
                    type="button"
                    role="tab"
                    id="tab-darfes-registros"
                    aria-controls="panel-darfes-registros"
                    aria-selected={pestana === 'registros'}
                    tabindex={pestana === 'registros' ? 0 : -1}
                    onkeydown={(evento) => moverPestana(evento, 0)}
                    onclick={() => activarPestana('registros')}
                >
                    Registros
                </button>
                <button
                    class="rounded-md px-3 py-1.5 text-xs font-medium transition {pestana ===
                    'reportes'
                        ? 'bg-institucional-50 text-institucional-700'
                        : 'text-slate-500 hover:bg-slate-50 hover:text-slate-700'}"
                    type="button"
                    role="tab"
                    id="tab-darfes-reportes"
                    aria-controls="panel-darfes-reportes"
                    aria-selected={pestana === 'reportes'}
                    tabindex={pestana === 'reportes' ? 0 : -1}
                    onkeydown={(evento) => moverPestana(evento, 1)}
                    onclick={() => activarPestana('reportes')}
                >
                    Reportes
                </button>
            </div>
            {#if pestana === 'reportes'}
                <button
                    class="boton-icono h-8 w-8"
                    type="button"
                    aria-label="Actualizar reportes"
                    title="Actualizar reportes"
                    disabled={cargandoReportes}
                    onclick={cargarReportes}
                >
                    <svg
                        class="h-4 w-4"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                        aria-hidden="true"
                    >
                        <path d="M20 11a8 8 0 1 0-2.3 5.7" />
                        <path d="M20 4v7h-7" />
                    </svg>
                </button>
            {/if}
            {#if pestana === 'registros' && app.permiso('darfes:crear')}
                <button class="btn-primario px-3.5 py-2 text-xs" type="button" onclick={abrirNuevo}>
                    <svg
                        class="h-3.5 w-3.5"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2"
                        stroke-linecap="round"
                        aria-hidden="true"
                    >
                        <path d="M12 5v14M5 12h14" />
                    </svg>
                    Nuevo DARFE
                </button>
            {/if}
        </div>
    </header>

    {#if pestana === 'registros'}
        <div
            id="panel-darfes-registros"
            role="tabpanel"
            aria-labelledby="tab-darfes-registros"
            class="tarjeta {menuColumnas ? 'overflow-visible' : 'overflow-hidden'}"
            aria-busy={cargando}
        >
            {#if cargando}
                <div class="h-0.5 w-full overflow-hidden bg-slate-100" aria-hidden="true">
                    <div class="h-full w-1/3 animate-pulse rounded-full bg-institucional-500"></div>
                </div>
            {/if}
            <div class="flex flex-wrap items-center gap-2 px-3 py-3 sm:px-4">
                <div class="relative min-w-0 flex-1 sm:min-w-64">
                    <svg
                        class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2"
                        stroke-linecap="round"
                        aria-hidden="true"
                    >
                        <circle cx="11" cy="11" r="7" />
                        <path d="m20 20-3.5-3.5" />
                    </svg>
                    <input
                        id="darfe-buscar"
                        class="campo h-9 border-slate-200 bg-slate-50/70 py-1.5 pl-9 pr-9 text-sm focus:bg-white"
                        type="search"
                        placeholder="Buscar por número, nombre, expediente, CURP, RFC o banco…"
                        aria-label="Buscar DARFES"
                        bind:value={filtros.buscar}
                        oninput={alCambiarBusqueda}
                        onkeydown={(evento) => {
                            if (evento.key === 'Enter') {
                                evento.preventDefault();
                                buscar();
                            } else if (evento.key === 'Escape' && filtros.buscar) {
                                evento.preventDefault();
                                evento.stopPropagation();
                                limpiarBusqueda();
                            }
                        }}
                    />
                    {#if filtros.buscar}
                        <button
                            class="boton-icono absolute right-1 top-1/2 h-7 w-7 -translate-y-1/2"
                            type="button"
                            aria-label="Limpiar búsqueda"
                            title="Limpiar búsqueda"
                            onclick={limpiarBusqueda}
                        >
                            <svg
                                class="h-3.5 w-3.5"
                                viewBox="0 0 24 24"
                                fill="none"
                                stroke="currentColor"
                                stroke-width="2"
                                stroke-linecap="round"
                                aria-hidden="true"
                            >
                                <path d="M6 6l12 12M18 6 6 18" />
                            </svg>
                        </button>
                    {/if}
                </div>
                <button
                    class="btn-secundario h-9 px-3 py-1.5 text-xs"
                    type="button"
                    onclick={buscar}
                    disabled={cargando}
                >
                    {cargando ? 'Buscando…' : 'Buscar'}
                </button>
                <div class="ml-auto flex items-center gap-0.5 border-l border-slate-100 pl-1.5">
                    <button
                        class="boton-icono relative h-9 w-9 {avanzado ? 'boton-icono-activo' : ''}"
                        type="button"
                        onclick={() => (avanzado = !avanzado)}
                        aria-expanded={avanzado}
                        aria-label="Filtros"
                        title={avanzado ? 'Ocultar filtros' : 'Filtros'}
                    >
                        <svg
                            class="h-4 w-4"
                            viewBox="0 0 24 24"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="2"
                            stroke-linecap="round"
                            aria-hidden="true"
                        >
                            <path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h13M21 18h-1" />
                            <circle cx="16" cy="6" r="2" />
                            <circle cx="10" cy="12" r="2" />
                            <circle cx="19" cy="18" r="2" />
                        </svg>
                        {#if filtrosAvanzados > 0}
                            <span
                                class="absolute -right-1 -top-1 inline-flex h-4 min-w-[16px] items-center justify-center rounded-full bg-institucional-500 px-1 text-[10px] font-semibold leading-none text-white"
                                aria-hidden="true"
                            >
                                {filtrosAvanzados}
                            </span>
                        {/if}
                    </button>
                    <div class="relative" bind:this={menuColumnasEl}>
                        <button
                            class="boton-icono h-9 w-9 {menuColumnas ? 'boton-icono-activo' : ''}"
                            type="button"
                            onclick={() => (menuColumnas = !menuColumnas)}
                            aria-expanded={menuColumnas}
                            aria-haspopup="true"
                            aria-label="Columnas visibles"
                            title="Columnas"
                        >
                            <svg
                                class="h-4 w-4"
                                viewBox="0 0 24 24"
                                fill="none"
                                stroke="currentColor"
                                stroke-width="2"
                                stroke-linecap="round"
                                aria-hidden="true"
                            >
                                <rect x="3" y="4" width="7" height="16" rx="1" />
                                <rect x="14" y="4" width="7" height="16" rx="1" />
                            </svg>
                        </button>
                        {#if menuColumnas}
                            <div
                                class="absolute right-0 z-20 mt-1 w-64 rounded-xl border border-slate-200 bg-white p-3 shadow-lg"
                                role="group"
                                aria-label="Columnas visibles"
                            >
                                <p class="mb-2 px-1.5 text-[11px] font-semibold uppercase tracking-wide text-slate-500">
                                    Columnas visibles
                                </p>
                                <div class="space-y-0.5">
                                    {#each COLUMNAS as columna}
                                        <label class="flex cursor-pointer items-center gap-2 rounded-md px-1.5 py-1 text-sm text-slate-700 hover:bg-slate-50">
                                            <input
                                                type="checkbox"
                                                class="accent-institucional-500"
                                                checked={columnas[columna.clave]}
                                                disabled={columnas[columna.clave] && columnasVisibles === 1}
                                                onchange={(evento) =>
                                                    alternarColumna(
                                                        columna.clave,
                                                        evento.currentTarget.checked
                                                    )}
                                            />
                                            {columna.etiqueta}
                                        </label>
                                    {/each}
                                </div>
                            </div>
                        {/if}
                    </div>
                    {#if app.permiso('darfes:exportar')}
                        <button
                            class="boton-icono h-9 w-9"
                            type="button"
                            onclick={exportar}
                            aria-label="Exportar a Excel"
                            title="Exportar a Excel"
                        >
                            <svg
                                class="h-4 w-4"
                                viewBox="0 0 24 24"
                                fill="none"
                                stroke="currentColor"
                                stroke-width="2"
                                stroke-linecap="round"
                                stroke-linejoin="round"
                                aria-hidden="true"
                            >
                                <path d="M12 4v10" />
                                <path d="m8 10 4 4 4-4" />
                                <path d="M5 19h14" />
                            </svg>
                        </button>
                    {/if}
                </div>
            </div>

            {#if avanzado}
                <div class="grid gap-3 border-t border-slate-100 bg-slate-50/40 px-3 py-4 sm:grid-cols-2 sm:px-4 lg:grid-cols-5">
                    <label class="block">
                        <span class="mb-1 block text-xs font-medium text-slate-600">Fecha desde</span>
                        <input class="campo h-9 py-1.5 text-xs" type="date" bind:value={filtros.fecha_desde} />
                    </label>
                    <label class="block">
                        <span class="mb-1 block text-xs font-medium text-slate-600">Fecha hasta</span>
                        <input class="campo h-9 py-1.5 text-xs" type="date" bind:value={filtros.fecha_hasta} />
                    </label>
                    <label class="block">
                        <span class="mb-1 block text-xs font-medium text-slate-600">Estatus</span>
                        <select class="campo h-9 py-1.5 text-xs" bind:value={filtros.estatus}>
                            <option value="">Todos</option>
                            {#each ESTATUS as estatus}
                                <option value={estatus}>{estatus}</option>
                            {/each}
                        </select>
                    </label>
                    <label class="block">
                        <span class="mb-1 block text-xs font-medium text-slate-600">Banco</span>
                        <input class="campo h-9 py-1.5 text-xs" bind:value={filtros.banco} />
                    </label>
                    <label class="block">
                        <span class="mb-1 block text-xs font-medium text-slate-600">Tipo</span>
                        <select class="campo h-9 py-1.5 text-xs" bind:value={filtros.tipo}>
                            <option value="">Todos</option>
                            {#each TIPOS as tipo}
                                <option value={tipo}>{tipo}</option>
                            {/each}
                        </select>
                    </label>
                    {#if rangoFechasInvalido}
                        <p
                            class="text-xs font-medium text-rose-600 sm:col-span-2 lg:col-span-5"
                            role="alert"
                        >
                            La fecha desde no puede ser posterior a la fecha hasta.
                        </p>
                    {/if}
                    <div class="flex items-end justify-end gap-2 sm:col-span-2 lg:col-span-5">
                        <button class="btn-secundario px-3 py-1.5 text-xs" type="button" onclick={limpiarFiltros}>
                            Limpiar filtros
                        </button>
                        <button
                            class="btn-primario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={buscar}
                            disabled={rangoFechasInvalido}
                        >
                            Aplicar filtros
                        </button>
                    </div>
                </div>
            {/if}

            {#if filtrosActivos.length > 0}
                <div
                    class="flex flex-wrap items-center gap-1.5 border-t border-slate-100 bg-slate-50/40 px-3 py-2 sm:px-4"
                    aria-label="Filtros activos"
                >
                    <span class="text-[11px] font-semibold uppercase tracking-wide text-slate-500">
                        Filtros:
                    </span>
                    {#each filtrosActivos as filtro (filtro.clave)}
                        <span
                            class="inline-flex max-w-full items-center gap-1 rounded-full border border-slate-200 bg-white py-0.5 pl-2 pr-1 text-xs text-slate-600"
                        >
                            <span class="max-w-56 truncate" title={`${filtro.etiqueta}: ${filtro.valor}`}>
                                {filtro.etiqueta}:
                                <strong class="font-semibold text-slate-800">{filtro.valor}</strong>
                            </span>
                            <button
                                class="inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full text-slate-500 transition hover:bg-slate-200 hover:text-slate-800"
                                type="button"
                                aria-label={`Quitar filtro ${filtro.etiqueta}: ${filtro.valor}`}
                                title="Quitar filtro"
                                onclick={() => quitarFiltro(filtro.clave)}
                            >
                                <svg
                                    class="h-3 w-3"
                                    viewBox="0 0 24 24"
                                    fill="none"
                                    stroke="currentColor"
                                    stroke-width="2.2"
                                    stroke-linecap="round"
                                    aria-hidden="true"
                                >
                                    <path d="M6 6l12 12M18 6 6 18" />
                                </svg>
                            </button>
                        </span>
                    {/each}
                    <button
                        class="ml-0.5 text-xs font-medium text-institucional-600 underline-offset-2 hover:underline"
                        type="button"
                        onclick={limpiarFiltros}
                    >
                        Limpiar todo
                    </button>
                </div>
            {/if}

            <!-- Región desplazable enfocable para navegación por teclado. -->
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <div
                class="max-h-[62vh] overflow-auto border-t border-slate-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-institucional-500"
                role="region"
                aria-label="Listado de DARFEs"
                tabindex="0"
            >
                <table class="tabla min-w-[1180px]">
                    <caption class="sr-only">
                        Listado de DARFEs
                    </caption>
                    <thead>
                        <tr>
                            {#if columnas.numero_darfe}<th scope="col">No. DARFE</th>{/if}
                            {#if columnas.folio_formato}<th scope="col">Folio</th>{/if}
                            {#if columnas.fecha}<th scope="col">Fecha</th>{/if}
                            {#if columnas.nombre}<th scope="col">Nombre</th>{/if}
                            {#if columnas.expediente}<th scope="col">Número de expediente</th>{/if}
                            {#if columnas.descripcion}<th scope="col">Descripción</th>{/if}
                            {#if columnas.monto}<th scope="col">Monto</th>{/if}
                            {#if columnas.numero_cuenta}<th scope="col">Número de cuenta</th>{/if}
                            {#if columnas.tipo}<th scope="col">Tipo</th>{/if}
                            {#if columnas.banco}<th scope="col">Banco</th>{/if}
                            {#if columnas.estatus}<th scope="col">Estatus</th>{/if}
                            {#if columnas.documentos}<th scope="col">Documentos</th>{/if}
                            <th scope="col" class="sticky right-0 w-px bg-slate-50 text-right">
                                <span class="sr-only">Acciones</span>
                            </th>
                        </tr>
                    </thead>
                    <tbody class="transition-opacity {cargando ? 'opacity-60' : ''}">
                        {#each registros as registro (registro.id)}
                            <tr class="group">
                                {#if columnas.numero_darfe}
                                    <td class="whitespace-nowrap align-top text-xs leading-5">
                                        <span class="block font-mono font-semibold uppercase text-institucional-700">
                                            {registro.numero_darfe}
                                        </span>
                                        <span class="mt-1 block space-y-0.5 text-[11px] uppercase leading-4 text-slate-500">
                                            <span class="block">Registro: {registro.registro || '—'}</span>
                                            <span class="block">CURP: {registro.curp || '—'}</span>
                                            <span class="block">RFC: {registro.rfc || '—'}</span>
                                        </span>
                                    </td>
                                {/if}
                                {#if columnas.folio_formato}
                                    <td class="whitespace-nowrap font-mono text-xs uppercase">
                                        {registro.folio_formato ?? '—'}
                                    </td>
                                {/if}
                                {#if columnas.fecha}
                                    <td>{fechaVisible(registro.fecha)}</td>
                                {/if}
                                {#if columnas.nombre}
                                    <td class="uppercase">{registro.nombre}</td>
                                {/if}
                                {#if columnas.expediente}
                                    <td class="whitespace-nowrap text-xs uppercase text-slate-700">
                                        {registro.expediente || '—'}
                                    </td>
                                {/if}
                                {#if columnas.descripcion}
                                    <td class="uppercase">{registro.descripcion || '—'}</td>
                                {/if}
                                {#if columnas.monto}
                                    <td class="tabular-nums">
                                        ${Number(registro.monto ?? 0).toLocaleString('es-MX', {
                                            minimumFractionDigits: 2
                                        })}
                                    </td>
                                {/if}
                                {#if columnas.numero_cuenta}
                                    <td class="whitespace-nowrap font-mono text-xs uppercase">
                                        {registro.numero_cuenta || '—'}
                                    </td>
                                {/if}
                                {#if columnas.tipo}
                                    <td class="uppercase">{registro.tipo}</td>
                                {/if}
                                {#if columnas.banco}
                                    <td class="uppercase">{registro.banco || '—'}</td>
                                {/if}
                                {#if columnas.estatus}
                                    <td>
                                        <span class="insignia uppercase {claseEstatus(registro.estatus)}">
                                            {registro.estatus}
                                        </span>
                                    </td>
                                {/if}
                                {#if columnas.documentos}
                                    {@const docs = (registro.documentos ?? []) as string[]}
                                    <td>
                                        {#if docs.length === 0}
                                            <span class="text-xs text-slate-400">—</span>
                                        {:else}
                                            <div class="flex flex-wrap gap-1">
                                                {#each CAMPOS_DOCUMENTO.filter((campo) => campo.clave !== 'DEPOSITO') as campo}
                                                    {#if docs.includes(campo.clave)}
                                                        <button
                                                            class="inline-flex items-center rounded-md border border-slate-200 bg-white px-1.5 py-0.5 text-[11px] font-medium text-slate-700 transition hover:border-institucional-500/40 hover:bg-institucional-50 hover:text-institucional-700"
                                                            type="button"
                                                            title={`Ver ${campo.etiqueta}`}
                                                            aria-label={`Ver documento ${campo.etiqueta} del DARFE ${registro.numero_darfe}`}
                                                            onclick={() => verDocumento(registro, campo.clave)}
                                                        >
                                                            {campo.etiqueta}
                                                        </button>
                                                    {/if}
                                                {/each}
                                                {#if docs.includes('DEPOSITO')}
                                                    <button
                                                        class="inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[11px] font-semibold transition {registro.deposito_coincide ===
                                                        true
                                                            ? 'border-emerald-200 bg-emerald-50 text-emerald-700 hover:bg-emerald-100'
                                                            : registro.deposito_coincide === false
                                                              ? 'border-rose-200 bg-rose-50 text-rose-700 hover:bg-rose-100'
                                                              : 'border-slate-200 bg-slate-50 text-slate-600 hover:bg-slate-100'}"
                                                        type="button"
                                                        aria-label={`Ver depósito del DARFE ${registro.numero_darfe}`}
                                                        title={registro.deposito_coincide === true
                                                            ? 'Cuenta, monto y nombre del depósito coinciden. Clic para ver.'
                                                            : registro.deposito_coincide === false
                                                              ? 'Los datos del depósito no coinciden con lo capturado. Clic para ver.'
                                                              : 'Depósito cargado sin validación. Clic para ver.'}
                                                        onclick={() => verDocumento(registro, 'DEPOSITO')}
                                                    >
                                                        Depósito
                                                        {registro.deposito_coincide === true
                                                            ? '✓'
                                                            : registro.deposito_coincide === false
                                                              ? '✗'
                                                              : '·'}
                                                    </button>
                                                {/if}
                                            </div>
                                        {/if}
                                    </td>
                                {/if}
                                <td
                                    class="sticky right-0 whitespace-nowrap bg-white text-right shadow-[-8px_0_10px_-10px_rgba(15,23,42,0.25)] group-hover:bg-slate-50"
                                >
                                    <div class="flex justify-end gap-1">
                                        {#if app.esAdministrador()}
                                            <button
                                                class="boton-icono h-7 w-7"
                                                type="button"
                                                onclick={() => abrirAuditoria(registro)}
                                                aria-label={`Ver auditoría del DARFE ${registro.numero_darfe}`}
                                                title="Auditoría"
                                            >
                                                <svg
                                                    class="h-4 w-4"
                                                    viewBox="0 0 24 24"
                                                    fill="none"
                                                    stroke="currentColor"
                                                    stroke-width="2"
                                                    stroke-linecap="round"
                                                    stroke-linejoin="round"
                                                    aria-hidden="true"
                                                >
                                                    <path d="M3 12a9 9 0 1 0 3-6.7" />
                                                    <path d="M3 4v5h5" />
                                                    <path d="M12 7v5l3 2" />
                                                </svg>
                                            </button>
                                        {/if}
                                        {#if app.permiso('darfes:editar')}
                                            <button
                                                class="boton-icono h-7 w-7"
                                                type="button"
                                                onclick={() => abrirEdicion(registro)}
                                                aria-label={`Editar DARFE ${registro.numero_darfe}`}
                                                title="Editar"
                                            >
                                                <svg
                                                    class="h-4 w-4"
                                                    viewBox="0 0 24 24"
                                                    fill="none"
                                                    stroke="currentColor"
                                                    stroke-width="2"
                                                    stroke-linecap="round"
                                                    stroke-linejoin="round"
                                                    aria-hidden="true"
                                                >
                                                    <path d="M12 20h9" />
                                                    <path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" />
                                                </svg>
                                            </button>
                                        {/if}
                                        {#if app.permiso('darfes:eliminar')}
                                            <button
                                                class="boton-icono h-7 w-7 hover:bg-rose-50 hover:text-rose-600"
                                                type="button"
                                                onclick={() => eliminar(registro)}
                                                aria-label={`Eliminar DARFE ${registro.numero_darfe}`}
                                                title="Eliminar"
                                            >
                                                <svg
                                                    class="h-4 w-4"
                                                    viewBox="0 0 24 24"
                                                    fill="none"
                                                    stroke="currentColor"
                                                    stroke-width="2"
                                                    stroke-linecap="round"
                                                    stroke-linejoin="round"
                                                    aria-hidden="true"
                                                >
                                                    <path d="M4 7h16" />
                                                    <path d="M9 7V4h6v3" />
                                                    <path d="M6 7l1 13h10l1-13" />
                                                    <path d="M10 11v5M14 11v5" />
                                                </svg>
                                            </button>
                                        {/if}
                                    </div>
                                </td>
                            </tr>
                        {:else}
                            <tr>
                                <td colspan={columnasVisibles + 1} class="px-4 py-14 text-center">
                                    {#if cargando}
                                        <span class="inline-flex items-center gap-2 text-sm text-slate-500">
                                            <svg
                                                class="h-4 w-4 animate-spin text-institucional-500"
                                                viewBox="0 0 24 24"
                                                fill="none"
                                                stroke="currentColor"
                                                stroke-width="2"
                                                stroke-linecap="round"
                                                aria-hidden="true"
                                            >
                                                <path d="M21 12a9 9 0 1 1-6.22-8.56" />
                                            </svg>
                                            Buscando…
                                        </span>
                                    {:else}
                                        <div class="mx-auto flex max-w-sm flex-col items-center gap-2">
                                            <span
                                                class="flex h-10 w-10 items-center justify-center rounded-full bg-slate-50 text-slate-400 ring-1 ring-inset ring-slate-100"
                                                aria-hidden="true"
                                            >
                                                <svg
                                                    class="h-5 w-5"
                                                    viewBox="0 0 24 24"
                                                    fill="none"
                                                    stroke="currentColor"
                                                    stroke-width="1.8"
                                                    stroke-linecap="round"
                                                    stroke-linejoin="round"
                                                >
                                                    <path d="M14 3v4a1 1 0 0 0 1 1h4" />
                                                    <path d="M5 3h9l5 5v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z" />
                                                    <path d="M8 13h8M8 17h5" />
                                                </svg>
                                            </span>
                                            <p class="text-sm font-medium text-slate-700">
                                                {filtrosActivos.length > 0
                                                    ? 'Sin resultados'
                                                    : 'Aún no hay DARFEs'}
                                            </p>
                                            <p class="text-xs text-slate-500">
                                                {filtrosActivos.length > 0
                                                    ? 'No hay DARFEs que coincidan con la búsqueda o los filtros.'
                                                    : 'Registra el primer DARFE para comenzar el control de apoyos y documentos.'}
                                            </p>
                                            {#if filtrosActivos.length > 0}
                                                <button
                                                    class="btn-secundario mt-1 px-3 py-1.5 text-xs"
                                                    type="button"
                                                    onclick={limpiarFiltros}
                                                >
                                                    Limpiar filtros
                                                </button>
                                            {:else if app.permiso('darfes:crear')}
                                                <button
                                                    class="btn-primario mt-1 px-3 py-1.5 text-xs"
                                                    type="button"
                                                    onclick={abrirNuevo}
                                                >
                                                    Crear DARFE
                                                </button>
                                            {/if}
                                        </div>
                                    {/if}
                                </td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            </div>
            <Paginacion
                {pagina}
                {paginas}
                total={total}
                onCambiar={(valor) => {
                    pagina = valor;
                    cargar();
                }}
            />
        </div>
    {:else}
        <div
            id="panel-darfes-reportes"
            role="tabpanel"
            aria-labelledby="tab-darfes-reportes"
            class="space-y-4"
            aria-busy={cargandoReportes}
        >
            {#if cargandoReportes}
                <div
                    class="h-0.5 animate-pulse rounded-full bg-institucional-500/70"
                    aria-hidden="true"
                ></div>
            {/if}
            <section class="grid grid-cols-2 gap-3 lg:grid-cols-4" aria-label="Resumen por estatus">
                {#if cargandoReportes && !reportes}
                    {#each [1, 2, 3, 4] as _}
                        <div class="h-[92px] animate-pulse rounded-xl bg-slate-100"></div>
                    {/each}
                {:else}
                    <div class="rounded-xl border border-slate-200 bg-white p-4 shadow-sm">
                        <p class="text-xs font-medium text-slate-500">Total de DARFEs</p>
                        <p class="mt-2 text-2xl font-semibold tabular-nums tracking-tight text-institucional-700">
                            {reportes?.total ?? 0}
                        </p>
                        <p class="mt-0.5 text-[11px] text-slate-500">Registros activos</p>
                    </div>
                    {#each reportesEstatus as item (item.estatus)}
                        <div class="rounded-xl border border-slate-200 bg-white p-4 shadow-sm">
                            <div class="flex items-center justify-between gap-2">
                                <p class="text-xs font-medium text-slate-500">
                                    {etiquetaEstatus(item.estatus)}
                                </p>
                                <span
                                    class="h-2 w-2 shrink-0 rounded-full {puntoEstatus(item.estatus)}"
                                    aria-hidden="true"
                                ></span>
                            </div>
                            <p class="mt-2 text-2xl font-semibold tabular-nums tracking-tight text-slate-900">
                                {item.total}
                            </p>
                            <p class="mt-0.5 text-[11px] text-slate-500">
                                {porcentaje(item.total, Number(reportes?.total ?? 0))}% del total
                            </p>
                        </div>
                    {/each}
                {/if}
            </section>

            <div class="grid gap-4 lg:grid-cols-2">
                <section class="tarjeta p-5">
                    <h3 class="mb-4 text-sm font-semibold text-slate-800">Por tipo de apoyo</h3>
                    <div class="space-y-3">
                        {#each reportesPorTipo as item (item.clave)}
                            <div>
                                <div class="flex items-center justify-between gap-3 text-sm">
                                    <span class="truncate text-slate-600" title={item.clave}>
                                        {item.clave}
                                    </span>
                                    <span class="shrink-0 font-semibold tabular-nums text-slate-800">
                                        {item.total}
                                        <span class="ml-1 text-xs font-normal text-slate-500">
                                            ({porcentaje(item.total, Number(reportes?.total ?? 0))}%)
                                        </span>
                                    </span>
                                </div>
                                <div class="mt-1.5 h-1.5 overflow-hidden rounded-full bg-slate-100">
                                    <div
                                        class="h-full rounded-full bg-institucional-500 transition-all"
                                        style:width={anchoBarra(item.total, maxPorTipo)}
                                    ></div>
                                </div>
                            </div>
                        {:else}
                            <p class="text-sm text-slate-500">
                                {cargandoReportes ? 'Cargando…' : 'Sin datos.'}
                            </p>
                        {/each}
                    </div>
                </section>

                <section class="tarjeta p-5">
                    <h3 class="mb-4 text-sm font-semibold text-slate-800">Por banco</h3>
                    <div class="space-y-3">
                        {#each reportes?.por_banco ?? [] as item (item.clave)}
                            <div>
                                <div class="flex items-center justify-between gap-3 text-sm">
                                    <span class="truncate text-slate-600" title={item.clave}>{item.clave}</span>
                                    <span class="shrink-0 font-semibold tabular-nums text-slate-800">
                                        {item.total}
                                        <span class="ml-1 text-xs font-normal text-slate-500">
                                            ({porcentaje(Number(item.total), Number(reportes?.total ?? 0))}%)
                                        </span>
                                    </span>
                                </div>
                                <div class="mt-1.5 h-1.5 overflow-hidden rounded-full bg-slate-100">
                                    <div
                                        class="h-full rounded-full bg-institucional-500 transition-all"
                                        style:width={anchoBarra(Number(item.total), maxPorBanco)}
                                    ></div>
                                </div>
                            </div>
                        {:else}
                            <p class="text-sm text-slate-500">
                                {cargandoReportes ? 'Cargando…' : 'Sin datos.'}
                            </p>
                        {/each}
                    </div>
                </section>
            </div>

            <div class="grid gap-4 lg:grid-cols-2">
                <section class="tarjeta p-5">
                    <h3 class="mb-4 text-sm font-semibold text-slate-800">Documentos cargados</h3>
                    <div class="space-y-3">
                        {#each pares(reportes?.documentos) as item (item.clave)}
                            <div>
                                <div class="flex items-center justify-between gap-3 text-sm">
                                    <span class="truncate text-slate-600">
                                        {etiquetaDocumento(item.clave)}
                                    </span>
                                    <span class="shrink-0 font-semibold tabular-nums text-slate-800">
                                        {item.total}
                                    </span>
                                </div>
                                <div class="mt-1.5 h-1.5 overflow-hidden rounded-full bg-slate-100">
                                    <div
                                        class="h-full rounded-full bg-institucional-500 transition-all"
                                        style:width={anchoBarra(item.total, maxDocumentos)}
                                    ></div>
                                </div>
                            </div>
                        {:else}
                            <p class="text-sm text-slate-500">
                                {cargandoReportes ? 'Cargando…' : 'Sin documentos.'}
                            </p>
                        {/each}
                    </div>
                </section>

                <section class="tarjeta p-5">
                    <div class="mb-4 flex items-baseline justify-between gap-3">
                        <h3 class="text-sm font-semibold text-slate-800">Por mes</h3>
                        <span class="text-xs text-slate-500">Últimos 12 meses</span>
                    </div>
                    <div class="space-y-3">
                        {#each reportesPorMes as item (item.clave)}
                            <div>
                                <div class="flex items-center justify-between gap-3 text-sm">
                                    <span class="text-slate-600">{item.clave}</span>
                                    <span class="shrink-0 font-semibold tabular-nums text-slate-800">
                                        {item.total}
                                    </span>
                                </div>
                                <div class="mt-1.5 h-1.5 overflow-hidden rounded-full bg-slate-100">
                                    <div
                                        class="h-full rounded-full bg-sky-500 transition-all"
                                        style:width={anchoBarra(item.total, maxPorMes)}
                                    ></div>
                                </div>
                            </div>
                        {:else}
                            <p class="text-sm text-slate-500">
                                {cargandoReportes ? 'Cargando…' : 'Sin datos.'}
                            </p>
                        {/each}
                    </div>
                </section>
            </div>

            <section class="tarjeta p-5">
                <h3 class="mb-2 text-sm font-semibold text-slate-800">Últimos DARFEs</h3>
                <ul class="divide-y divide-slate-100">
                    {#each reportes?.recientes ?? [] as item (item.id)}
                        <li class="flex flex-wrap items-center gap-x-3 gap-y-1 py-2.5 text-sm">
                            <span class="font-mono text-xs font-semibold text-institucional-700">
                                {item.numero_darfe}
                            </span>
                            <span class="min-w-0 flex-1 truncate uppercase text-slate-600" title={item.nombre}>
                                {item.nombre}
                            </span>
                            <span class="text-xs text-slate-500">{fechaVisible(item.fecha)}</span>
                            <span class="insignia {claseEstatus(item.estatus)}">{item.estatus}</span>
                        </li>
                    {:else}
                        <li class="py-4 text-sm text-slate-500">
                            {cargandoReportes ? 'Cargando…' : 'Sin registros.'}
                        </li>
                    {/each}
                </ul>
            </section>
        </div>
    {/if}
</div>

{#if modal}
    <Modal
        titulo={editandoId ? 'Editar DARFE' : 'Nuevo DARFE'}
        ancho={85}
        cerrarFondo={false}
        oncerrar={cerrarModal}
    >
        <form
            class="space-y-4"
            novalidate
            onsubmit={(evento) => {
                evento.preventDefault();
                guardar();
            }}
        >
            {#if app.esAdministrador()}
                <section class="rounded-xl border border-slate-200 bg-slate-50/50 p-4 sm:p-5">
                    <div class="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
                        <div class="flex items-start gap-3">
                            <span
                                class="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-white text-institucional-600 ring-1 ring-slate-200"
                                aria-hidden="true"
                            >
                                <svg
                                    viewBox="0 0 24 24"
                                    fill="none"
                                    stroke="currentColor"
                                    stroke-width="1.8"
                                    class="h-5 w-5"
                                >
                                    <path
                                        stroke-linecap="round"
                                        stroke-linejoin="round"
                                        d="M14 3v4a1 1 0 0 0 1 1h4M5 3h9l5 5v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm2 11h6m-6 3h4"
                                    />
                                </svg>
                            </span>
                            <div class="min-w-0">
                                <h3 class="text-sm font-semibold text-slate-800">
                                    Leer PDF del depósito
                                </h3>
                                <p class="mt-0.5 text-xs leading-relaxed text-slate-500">
                                    Seleccione el comprobante para completar los datos del formulario.
                                    El PDF quedará adjunto como documento de depósito al guardar.
                                </p>
                            </div>
                        </div>
                        <div class="flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-center">
                            <label
                                class="btn-secundario w-full cursor-pointer focus-within:ring-2 focus-within:ring-institucional-500 focus-within:ring-offset-2 sm:w-auto"
                                class:opacity-60={leyendoDeposito}
                            >
                                <span>{leyendoDeposito ? 'Leyendo…' : 'Seleccionar PDF del depósito'}</span>
                                <input
                                    class="sr-only"
                                    type="file"
                                    accept="application/pdf"
                                    onchange={leerDepositoArchivo}
                                    disabled={leyendoDeposito}
                                />
                            </label>
                            {#if editandoId && documentosExistentes.includes('DEPOSITO')}
                                <button
                                    class="btn-secundario w-full sm:w-auto"
                                    type="button"
                                    onclick={leerDepositoGuardado}
                                    disabled={leyendoDeposito}
                                >
                                    {leyendoDeposito ? 'Leyendo…' : 'Leer depósito guardado'}
                                </button>
                            {/if}
                        </div>
                    </div>
                    {#if avisoDeposito}
                        <p
                            class="mt-3 rounded-lg border border-slate-200 bg-white px-3 py-2 text-xs leading-relaxed text-slate-600"
                            role="status"
                        >
                            {avisoDeposito}
                        </p>
                    {/if}
                </section>
            {/if}

            <div
                class="sticky top-0 z-10 -mx-4 border-b border-slate-200 bg-white px-4 sm:-mx-5 sm:px-5"
            >
                <div
                    class="flex gap-5 overflow-x-auto"
                    role="tablist"
                    aria-label="Secciones del formulario DARFE"
                >
                    {#each PESTANAS_FORM as pestana, indice (pestana.clave)}
                        <button
                            id={`tab-${pestana.clave}`}
                            class="-mb-px inline-flex shrink-0 items-center whitespace-nowrap border-b-2 py-2.5 text-sm font-medium transition {pestanaForm ===
                            pestana.clave
                                ? 'border-institucional-500 text-institucional-700'
                                : 'border-transparent text-slate-500 hover:border-slate-300 hover:text-slate-700'}"
                            type="button"
                            role="tab"
                            aria-selected={pestanaForm === pestana.clave}
                            aria-controls="darfe-form-panel"
                            tabindex={pestanaForm === pestana.clave ? 0 : -1}
                            onkeydown={(evento) => moverPestanaForm(evento, indice)}
                            onclick={() => (pestanaForm = pestana.clave)}
                        >
                            {pestana.etiqueta}
                            {#if pestana.clave === 'documentos' && documentosNuevos > 0}
                                <span
                                    class="ml-1.5 rounded-full bg-institucional-50 px-1.5 py-0.5 text-[10px] font-semibold leading-none text-institucional-700"
                                    title={`${documentosNuevos} archivo${documentosNuevos === 1 ? '' : 's'} nuevo${documentosNuevos === 1 ? '' : 's'}`}
                                >
                                    {documentosNuevos}
                                </span>
                            {/if}
                            {#if pestana.clave === 'campos' && form.campos_extra.length > 0}
                                <span
                                    class="ml-1.5 rounded-full bg-slate-100 px-1.5 py-0.5 text-[10px] font-semibold leading-none text-slate-600"
                                >
                                    {form.campos_extra.length}
                                </span>
                            {/if}
                            {#if pestanasConError.has(pestana.clave)}
                                <span class="ml-1.5 h-1.5 w-1.5 rounded-full bg-rose-500" aria-hidden="true"></span>
                                <span class="sr-only">(tiene errores)</span>
                            {/if}
                        </button>
                    {/each}
                </div>
            </div>

            <div
                id="darfe-form-panel"
                role="tabpanel"
                aria-labelledby={`tab-${pestanaForm}`}
                class="space-y-4"
            >
            {#if pestanaForm === 'generales'}
                <section class="space-y-4">
                    <div class="mb-4">
                        <h3 class="text-sm font-semibold text-slate-800">Identificación del DARFE</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Datos principales del documento y su clasificación.
                        </p>
                    </div>
                    <div class="grid gap-4 md:grid-cols-2 xl:grid-cols-4">
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">No. de DARFE</span>
                            <input
                                id="darfe-numero_darfe"
                                class="campo font-mono uppercase"
                                class:campo-invalido={Boolean(erroresFormulario.numero_darfe)}
                                maxlength="100"
                                bind:value={form.numero_darfe}
                                aria-invalid={Boolean(erroresFormulario.numero_darfe)}
                                aria-describedby={erroresFormulario.numero_darfe
                                    ? 'err-numero_darfe'
                                    : undefined}
                                oninput={() => limpiarError('numero_darfe')}
                                required
                            />
                            {#if erroresFormulario.numero_darfe}
                                <span id="err-numero_darfe" class="mt-1 block text-xs text-rose-600">
                                    {erroresFormulario.numero_darfe}
                                </span>
                            {/if}
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Fecha</span>
                            <input
                                id="darfe-fecha"
                                class="campo"
                                class:campo-invalido={Boolean(erroresFormulario.fecha)}
                                type="date"
                                bind:value={form.fecha}
                                aria-invalid={Boolean(erroresFormulario.fecha)}
                                aria-describedby={erroresFormulario.fecha ? 'err-fecha' : undefined}
                                oninput={() => limpiarError('fecha')}
                                required
                            />
                            {#if erroresFormulario.fecha}
                                <span id="err-fecha" class="mt-1 block text-xs text-rose-600">
                                    {erroresFormulario.fecha}
                                </span>
                            {/if}
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Tipo</span>
                            <select
                                id="darfe-tipo"
                                class="campo"
                                class:campo-invalido={Boolean(erroresFormulario.tipo)}
                                bind:value={form.tipo}
                                disabled={Boolean(editandoId)}
                                aria-invalid={Boolean(erroresFormulario.tipo)}
                                onchange={() => limpiarError('tipo')}
                            >
                                {#each TIPOS as tipo}
                                    <option value={tipo}>{tipo}</option>
                                {/each}
                            </select>
                            {#if erroresFormulario.tipo}
                                <span id="err-tipo" class="mt-1 block text-xs text-rose-600">
                                    {erroresFormulario.tipo}
                                </span>
                            {:else if form.tipo === 'CANASTA' && !editandoId}
                                <span class="mt-1.5 block text-xs text-slate-500">
                                    Se crearán 3 registros mensuales automáticamente.
                                </span>
                            {/if}
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Estatus</span>
                            <select
                                id="darfe-estatus"
                                class="campo"
                                class:campo-invalido={Boolean(erroresFormulario.estatus)}
                                bind:value={form.estatus}
                                aria-invalid={Boolean(erroresFormulario.estatus)}
                                onchange={() => limpiarError('estatus')}
                            >
                                {#each ESTATUS as estatus}
                                    <option value={estatus}>{estatus}</option>
                                {/each}
                            </select>
                            {#if erroresFormulario.estatus}
                                <span id="err-estatus" class="mt-1 block text-xs text-rose-600">
                                    {erroresFormulario.estatus}
                                </span>
                            {/if}
                        </label>
                        <label class="block text-sm md:col-span-2 xl:col-span-4">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Nombre</span>
                            <input
                                id="darfe-nombre"
                                class="campo uppercase"
                                class:campo-invalido={Boolean(erroresFormulario.nombre)}
                                maxlength="200"
                                bind:value={form.nombre}
                                aria-invalid={Boolean(erroresFormulario.nombre)}
                                aria-describedby={erroresFormulario.nombre ? 'err-nombre' : undefined}
                                oninput={() => limpiarError('nombre')}
                                required
                            />
                            {#if erroresFormulario.nombre}
                                <span id="err-nombre" class="mt-1 block text-xs text-rose-600">
                                    {erroresFormulario.nombre}
                                </span>
                            {/if}
                        </label>
                        <label class="block text-sm md:col-span-2 xl:col-span-4">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Descripción</span>
                            <textarea
                                id="darfe-descripcion"
                                class="campo min-h-[88px] resize-y uppercase"
                                maxlength="500"
                                bind:value={form.descripcion}
                                disabled={form.tipo === 'CANASTA'}
                                placeholder={form.tipo === 'CANASTA'
                                    ? 'Se generará automáticamente para cada canasta'
                                    : 'Descripción del DARFE'}
                            ></textarea>
                        </label>
                    </div>
                </section>

                {#if editandoId && app.permiso('darfes:folio')}
                    <section class="space-y-4">
                        <div class="flex flex-col gap-3 lg:flex-row lg:items-end lg:justify-between">
                            <div>
                                <h3 class="text-sm font-semibold text-slate-800">Folio del recibo</h3>
                                <p class="mt-0.5 max-w-md text-xs leading-relaxed text-slate-500">
                                    Solo el administrador puede cambiar o quitar el folio asignado. Al
                                    quitarlo, la próxima descarga asigna uno nuevo.
                                </p>
                            </div>
                            <div class="flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-end">
                                <label class="block w-full text-sm sm:w-auto">
                                    <span class="mb-1.5 block text-xs font-medium text-slate-600">Folio</span>
                                    <input
                                        id="darfe-folio"
                                        class="campo w-full font-mono sm:w-32"
                                        class:campo-invalido={Boolean(errorFolio)}
                                        type="number"
                                        min="1"
                                        step="1"
                                        bind:value={folioFormulario}
                                        aria-invalid={Boolean(errorFolio)}
                                        aria-describedby={errorFolio ? 'err-folio' : 'ayuda-folio'}
                                        oninput={() => (errorFolio = '')}
                                    />
                                    {#if errorFolio}
                                        <span id="err-folio" class="mt-1 block text-xs text-rose-600" role="alert">
                                            {errorFolio}
                                        </span>
                                    {:else}
                                        <span id="ayuda-folio" class="mt-1 block text-xs text-slate-500">
                                            {folioAsignado ? `Folio actual: ${folioAsignado}` : 'Sin folio asignado'}
                                        </span>
                                    {/if}
                                </label>
                                <button
                                    class="btn-secundario w-full sm:w-auto"
                                    type="button"
                                    onclick={guardarFolio}
                                    disabled={guardandoFolio || quitandoFolio || guardando}
                                >
                                    {guardandoFolio ? 'Guardando…' : 'Guardar folio'}
                                </button>
                                {#if folioAsignado && app.esAdministrador()}
                                    <button
                                        class="btn-peligro w-full sm:w-auto"
                                        type="button"
                                        onclick={quitarFolio}
                                        disabled={guardandoFolio || quitandoFolio || guardando}
                                    >
                                        {quitandoFolio ? 'Quitando…' : 'Quitar folio'}
                                    </button>
                                {/if}
                            </div>
                        </div>
                    </section>
                {/if}
            {/if}

            {#if pestanaForm === 'pago'}
                <section class="space-y-4">
                    <div class="mb-4">
                        <h3 class="text-sm font-semibold text-slate-800">Datos de pago</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Importe, cuenta y banco destino para la transferencia.
                        </p>
                    </div>
                    <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Monto</span>
                            <div class="relative">
                                <span
                                    class="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-sm text-slate-500"
                                    aria-hidden="true"
                                >
                                    $
                                </span>
                                <input
                                    id="darfe-monto"
                                    class="campo pl-7 font-mono"
                                    class:campo-invalido={Boolean(erroresFormulario.monto)}
                                    type="number"
                                    inputmode="decimal"
                                    min="0"
                                    step="0.01"
                                    bind:value={form.monto}
                                    aria-invalid={Boolean(erroresFormulario.monto)}
                                    aria-describedby={erroresFormulario.monto ? 'err-monto' : undefined}
                                    oninput={() => limpiarError('monto')}
                                    required
                                />
                            </div>
                            {#if erroresFormulario.monto}
                                <span id="err-monto" class="mt-1 block text-xs text-rose-600">
                                    {erroresFormulario.monto}
                                </span>
                            {/if}
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Número de cuenta</span>
                            <input
                                class="campo font-mono uppercase"
                                maxlength="50"
                                bind:value={form.numero_cuenta}
                            />
                        </label>
                        <label class="block text-sm sm:col-span-2 lg:col-span-1">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Banco</span>
                            <input
                                class="campo uppercase"
                                bind:value={form.banco}
                                placeholder="Banco destino"
                            />
                        </label>
                    </div>
                </section>
            {/if}

            {#if pestanaForm === 'contacto'}
                <section class="space-y-4">
                    <div class="mb-4">
                        <h3 class="text-sm font-semibold text-slate-800">Datos personales y contacto</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Datos de contacto y del expediente relacionado con el DARFE.
                        </p>
                    </div>
                    <div class="grid gap-4 md:grid-cols-2 lg:grid-cols-4">
                        <label class="block text-sm md:col-span-2">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Número de expediente
                            </span>
                            <input
                                id="darfe-expediente"
                                class="campo uppercase"
                                class:campo-invalido={Boolean(erroresFormulario.expediente)}
                                maxlength="200"
                                bind:value={form.expediente}
                                aria-invalid={Boolean(erroresFormulario.expediente)}
                                aria-describedby={erroresFormulario.expediente
                                    ? 'err-expediente'
                                    : undefined}
                                oninput={() => limpiarError('expediente')}
                                onblur={() => (form.expediente = normalizarExpediente(form.expediente))}
                            />
                            {#if erroresFormulario.expediente}
                                <span id="err-expediente" class="mt-1 block text-xs text-rose-600">
                                    {erroresFormulario.expediente}
                                </span>
                            {/if}
                            <div class="mt-2 flex flex-wrap items-center gap-2">
                                <button
                                    class="btn-secundario px-2.5 py-1.5 text-xs"
                                    type="button"
                                    onclick={consultarExpediente}
                                    disabled={consultandoExpediente}
                                >
                                    {consultandoExpediente ? 'Consultando…' : 'Consultar expediente'}
                                </button>
                                {#if avisoConsulta}
                                    <span class="text-xs text-slate-600" role="status">
                                        {avisoConsulta}
                                    </span>
                                {/if}
                            </div>
                        </label>
                        <label class="block text-sm md:col-span-2">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Número de registro
                            </span>
                            <input
                                class="campo uppercase"
                                maxlength="100"
                                bind:value={form.registro}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">CURP</span>
                            <input class="campo font-mono uppercase" maxlength="18" bind:value={form.curp} />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">RFC</span>
                            <input class="campo font-mono uppercase" maxlength="13" bind:value={form.rfc} />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Teléfono</span>
                            <input
                                class="campo uppercase"
                                type="tel"
                                maxlength="30"
                                bind:value={form.telefono}
                                placeholder="55 5555 5555"
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">Correo</span>
                            <input
                                id="darfe-correo"
                                class="campo uppercase"
                                class:campo-invalido={Boolean(erroresFormulario.correo)}
                                type="email"
                                maxlength="200"
                                bind:value={form.correo}
                                aria-invalid={Boolean(erroresFormulario.correo)}
                                aria-describedby={erroresFormulario.correo ? 'err-correo' : undefined}
                                oninput={() => limpiarError('correo')}
                                placeholder="persona@ejemplo.mx"
                            />
                            {#if erroresFormulario.correo}
                                <span id="err-correo" class="mt-1 block text-xs text-rose-600">
                                    {erroresFormulario.correo}
                                </span>
                            {/if}
                        </label>
                    </div>
                </section>
            {/if}

            {#if pestanaForm === 'documentos'}
                <section class="space-y-4">
                    <div class="flex flex-col gap-1 sm:flex-row sm:items-end sm:justify-between">
                        <div>
                            <h3 class="text-sm font-semibold text-slate-800">Documentos</h3>
                            <p class="mt-0.5 text-xs text-slate-500">
                                Adjunta archivos PDF o imágenes (máximo 8 MB por archivo) para cada
                                tipo de documento.
                            </p>
                        </div>
                        {#if editandoId}
                            <span class="text-xs text-slate-500">
                                Los archivos nuevos reemplazan al existente.
                            </span>
                        {/if}
                    </div>

                    {#if editandoId}
                        <div class="rounded-lg border border-slate-200 bg-slate-50/50 p-4">
                            <p class="text-sm font-semibold text-slate-800">
                                Importar desde Paperless-ngx
                            </p>
                            <div
                                class="mt-3 grid gap-3 sm:grid-cols-[minmax(0,160px)_minmax(0,220px)_auto] sm:items-end"
                            >
                                <label class="block text-sm">
                                    <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                        ID del documento
                                    </span>
                                    <input
                                        class="campo"
                                        inputmode="numeric"
                                        bind:value={paperlessId}
                                        placeholder="123"
                                    />
                                </label>
                                <label class="block text-sm">
                                    <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                        Campo destino
                                    </span>
                                    <select class="campo" bind:value={paperlessCampo}>
                                        {#each CAMPOS_DOCUMENTO as campo}
                                            <option value={campo.clave}>{campo.etiqueta}</option>
                                        {/each}
                                    </select>
                                </label>
                                <button
                                    class="btn-secundario w-full sm:w-auto"
                                    type="button"
                                    onclick={importarPaperless}
                                    disabled={importandoPaperless}
                                >
                                    {importandoPaperless ? 'Importando…' : 'Importar'}
                                </button>
                            </div>
                        </div>
                    {:else}
                        <p class="rounded-lg border border-dashed border-slate-200 bg-slate-50/40 px-3 py-2.5 text-xs text-slate-500">
                            Guarde el DARFE para importar documentos desde Paperless-ngx.
                        </p>
                    {/if}

                    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                        {#each CAMPOS_DOCUMENTO as campo (campo.clave)}
                            {@const errorDoc = erroresFormulario[`doc_${campo.clave}`]}
                            {@const archivoNuevo = archivos[campo.clave]}
                            {@const guardado = documentosExistentes.includes(campo.clave)}
                            <div
                                class="flex flex-col rounded-lg border border-dashed p-3.5 text-sm transition {arrastrando ===
                                campo.clave
                                    ? 'border-institucional-500 bg-institucional-50/70 ring-2 ring-institucional-500/20'
                                    : errorDoc
                                      ? 'border-rose-300 bg-rose-50/40'
                                      : archivoNuevo
                                        ? 'border-emerald-300 bg-emerald-50/30'
                                        : 'border-slate-200 bg-white hover:border-institucional-500/60 hover:bg-institucional-50/30'}"
                                role="group"
                                aria-label={campo.etiqueta}
                                ondragover={(evento) => {
                                    evento.preventDefault();
                                    arrastrando = campo.clave;
                                }}
                                ondragenter={(evento) => {
                                    evento.preventDefault();
                                    arrastrando = campo.clave;
                                }}
                                ondragleave={(evento) => {
                                    if (
                                        !evento.currentTarget.contains(
                                            evento.relatedTarget as Node | null
                                        ) &&
                                        arrastrando === campo.clave
                                    ) {
                                        arrastrando = null;
                                    }
                                }}
                                ondrop={(evento) => soltarArchivo(evento, campo.clave)}
                            >
                                <div class="flex items-start justify-between gap-2">
                                    <div class="min-w-0">
                                        <p class="truncate font-semibold text-slate-700">
                                            {campo.etiqueta}
                                        </p>
                                        <p class="mt-0.5 text-xs text-slate-500">
                                            {arrastrando === campo.clave
                                                ? 'Suelta el archivo aquí'
                                                : 'Arrastra o selecciona PDF/imagen'}
                                        </p>
                                    </div>
                                    {#if archivoNuevo}
                                        <span class="insignia shrink-0 bg-institucional-50 text-institucional-700">
                                            Nuevo
                                        </span>
                                    {:else if guardado}
                                        <span class="insignia shrink-0 bg-emerald-50 text-emerald-700">
                                            Guardado
                                        </span>
                                    {/if}
                                </div>
                                <div class="mt-3 flex flex-1 flex-col gap-2">
                                    {#key `${campo.clave}-${versionArchivos}`}
                                        <label
                                            class="btn-secundario w-full cursor-pointer justify-center text-xs focus-within:ring-2 focus-within:ring-institucional-500 focus-within:ring-offset-2"
                                        >
                                            {archivoNuevo ? 'Cambiar archivo' : 'Seleccionar archivo'}
                                            <input
                                                id={`darfe-doc-${campo.clave}`}
                                                class="sr-only"
                                                type="file"
                                                accept="application/pdf,image/*"
                                                onchange={(evento) =>
                                                    seleccionarArchivo(evento, campo.clave)}
                                            />
                                        </label>
                                    {/key}
                                    {#if archivoNuevo}
                                        <div class="flex items-center justify-between gap-2">
                                            <p
                                                class="min-w-0 truncate text-xs font-medium text-emerald-700"
                                                title={archivoNuevo.name}
                                            >
                                                {archivoNuevo.name}
                                            </p>
                                            <button
                                                class="shrink-0 text-xs font-medium text-rose-600 underline-offset-2 hover:underline"
                                                type="button"
                                                onclick={() => quitarArchivo(campo.clave)}
                                                aria-label={`Quitar archivo ${campo.etiqueta}`}
                                            >
                                                Quitar
                                            </button>
                                        </div>
                                    {:else if guardado}
                                        <p class="text-xs text-slate-500">Archivo actual guardado</p>
                                    {/if}
                                    {#if errorDoc}
                                        <p class="text-xs text-rose-600" role="alert">{errorDoc}</p>
                                    {/if}
                                    {#if guardado}
                                        <button
                                            class="text-left text-xs font-medium text-institucional-600 underline underline-offset-2 hover:text-institucional-700"
                                            type="button"
                                            onclick={() => verDocumento({ id: editandoId }, campo.clave)}
                                            aria-label={`Ver documento actual ${campo.etiqueta}`}
                                        >
                                            Ver actual
                                        </button>
                                    {/if}
                                </div>
                            </div>
                        {/each}
                    </div>
                </section>
            {/if}

            {#if pestanaForm === 'campos'}
                <section class="space-y-4">
                    <div class="flex flex-wrap items-center justify-between gap-3">
                        <div>
                            <h3 class="text-sm font-semibold text-slate-800">Campos adicionales</h3>
                            <p class="mt-0.5 text-xs text-slate-500">
                                Agrega pares de nombre y valor para información extra del DARFE.
                            </p>
                        </div>
                        <button
                            class="btn-secundario w-full sm:w-auto"
                            type="button"
                            onclick={agregarCampo}
                            disabled={form.campos_extra.length >= 30}
                            title={form.campos_extra.length >= 30
                                ? 'Máximo 30 campos adicionales'
                                : 'Agregar un par de nombre y valor'}
                        >
                            Agregar campo
                        </button>
                    </div>
                    {#if erroresFormulario.campos_extra}
                        <p class="text-xs font-medium text-rose-600" role="alert">
                            {erroresFormulario.campos_extra}
                        </p>
                    {/if}
                    {#if form.campos_extra.length === 0}
                        <div
                            class="rounded-lg border border-dashed border-slate-200 bg-slate-50/40 px-4 py-6 text-center text-sm text-slate-500"
                        >
                            Aún no hay campos adicionales. Usa “Agregar campo” para registrar
                            información extra.
                        </div>
                    {:else}
                        <div class="space-y-3">
                            {#each form.campos_extra as campo, indice (indice)}
                                {@const errorNombre = erroresFormulario[`campo_${indice}_nombre`]}
                                {@const errorValor = erroresFormulario[`campo_${indice}_valor`]}
                                <div
                                    class="grid gap-3 rounded-lg border border-slate-200 bg-white p-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] sm:items-end"
                                >
                                    <label class="block text-sm">
                                        <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                            Nombre del campo
                                        </span>
                                        <input
                                            id={`darfe-campo-${indice}-nombre`}
                                            class="campo uppercase"
                                            class:campo-invalido={Boolean(errorNombre)}
                                            maxlength="80"
                                            placeholder="Ej. Referencia"
                                            bind:value={campo.nombre}
                                            aria-invalid={Boolean(errorNombre)}
                                            aria-describedby={errorNombre
                                                ? `err-campo-${indice}-nombre`
                                                : undefined}
                                            oninput={() => limpiarError(`campo_${indice}_nombre`)}
                                        />
                                        {#if errorNombre}
                                            <span
                                                id={`err-campo-${indice}-nombre`}
                                                class="mt-1 block text-xs text-rose-600"
                                            >
                                                {errorNombre}
                                            </span>
                                        {/if}
                                    </label>
                                    <label class="block text-sm">
                                        <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                            Valor
                                        </span>
                                        <input
                                            id={`darfe-campo-${indice}-valor`}
                                            class="campo uppercase"
                                            class:campo-invalido={Boolean(errorValor)}
                                            maxlength="500"
                                            placeholder="Valor"
                                            bind:value={campo.valor}
                                            aria-invalid={Boolean(errorValor)}
                                            aria-describedby={errorValor
                                                ? `err-campo-${indice}-valor`
                                                : undefined}
                                            oninput={() => limpiarError(`campo_${indice}_valor`)}
                                        />
                                        {#if errorValor}
                                            <span
                                                id={`err-campo-${indice}-valor`}
                                                class="mt-1 block text-xs text-rose-600"
                                            >
                                                {errorValor}
                                            </span>
                                        {/if}
                                    </label>
                                    <button
                                        class="btn-secundario w-full sm:w-auto"
                                        type="button"
                                        onclick={() => quitarCampo(indice)}
                                        aria-label={`Quitar campo adicional ${indice + 1}`}
                                    >
                                        Quitar
                                    </button>
                                </div>
                            {/each}
                        </div>
                    {/if}
                </section>
            {/if}
            </div>

            {#if errorFormulario}
                <div
                    class="flex items-start gap-2 rounded-xl border border-rose-200 bg-rose-50 px-3.5 py-3 text-sm text-rose-700"
                    role="alert"
                >
                    <svg
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="1.8"
                        class="mt-0.5 h-4 w-4 shrink-0"
                        aria-hidden="true"
                    >
                        <path
                            stroke-linecap="round"
                            stroke-linejoin="round"
                            d="M12 9v4m0 4h.01M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0Z"
                        />
                    </svg>
                    <p class="min-w-0 break-words">{errorFormulario}</p>
                </div>
            {/if}

            <div
                class="sticky bottom-0 z-20 -mx-4 -mb-4 grid grid-cols-2 gap-2 rounded-b-xl border-t border-slate-200 bg-white px-4 py-3 sm:-mx-5 sm:-mb-5 sm:flex sm:flex-wrap sm:justify-end sm:px-5"
            >
                {#if editandoId && app.permiso('darfes:duplicar')}
                    <button
                        class="btn-secundario col-span-2 w-full sm:w-auto"
                        type="button"
                        onclick={duplicar}
                        disabled={ocupadoFormulario}
                        title="Crea un nuevo DARFE con los mismos datos; el número se captura de nuevo"
                    >
                        Duplicar
                    </button>
                {/if}
                <button
                    class="btn-secundario col-span-2 w-full sm:w-auto"
                    type="button"
                    onclick={generarFormato}
                    disabled={ocupadoFormulario}
                    title="Asigna el folio anual y descarga el recibo en Word"
                >
                    Descargar formato DOCX
                </button>
                <button
                    class="btn-secundario w-full sm:w-auto"
                    type="button"
                    onclick={cerrarModal}
                    disabled={ocupadoFormulario}
                >
                    Cancelar
                </button>
                <button class="btn-primario w-full sm:w-auto" type="submit" disabled={ocupadoFormulario}>
                    {guardando ? 'Guardando…' : 'Guardar'}
                </button>
            </div>
        </form>
    </Modal>
{/if}

{#if vistaDocumento}
    <Modal
        titulo={`Documento: ${vistaDocumento.nombre}`}
        ancho={80}
        oncerrar={cerrarVista}
    >
        {#if vistaDocumento.mime.startsWith('image/')}
            <img
                src={vistaDocumento.url}
                alt={vistaDocumento.nombre}
                class="mx-auto max-h-[70vh] max-w-full object-contain"
            />
        {:else if vistaDocumento.mime === 'application/pdf'}
            <iframe
                src={vistaDocumento.url}
                title={vistaDocumento.nombre}
                class="h-[70vh] w-full rounded-lg border border-slate-200"
            ></iframe>
        {:else}
            <p class="rounded-lg bg-slate-50 px-3 py-4 text-sm text-slate-600">
                Este tipo de archivo no se puede previsualizar. Descárgalo para abrirlo con el
                programa correspondiente.
            </p>
        {/if}

        <div class="mt-4 flex flex-wrap justify-end gap-2">
            <button
                class="btn-secundario"
                type="button"
                onclick={() => descargarDocumento({ id: vistaDocumento!.id }, vistaDocumento!.campo)}
            >
                Descargar
            </button>
            <button class="btn-primario" type="button" onclick={cerrarVista}>Cerrar</button>
        </div>
    </Modal>
{/if}

{#if auditoriaAbierta}
    <Modal
        titulo={`Auditoría · ${auditoriaDarfe?.numero_darfe ?? 'DARFE'}`}
        ancho={80}
        oncerrar={cerrarAuditoria}
    >
        <div class="space-y-4">
            <div class="flex flex-wrap items-start justify-between gap-2">
                <div>
                    <p class="text-sm text-slate-600">
                        Historial completo de cambios del DARFE. Solo el Administrador puede consultarlo.
                    </p>
                    <p class="mt-1 text-xs text-slate-500">
                        CURP, RFC y número de cuenta se muestran parcialmente enmascarados.
                    </p>
                </div>
                <span class="insignia bg-slate-100 text-slate-600">
                    {auditoriaEventos.length} evento{auditoriaEventos.length === 1 ? '' : 's'}
                </span>
            </div>

            {#if auditoriaCargando}
                <div class="space-y-2" aria-label="Cargando auditoría">
                    {#each Array(3) as _}
                        <div class="h-20 animate-pulse rounded-lg bg-slate-100"></div>
                    {/each}
                </div>
            {:else if auditoriaError}
                <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">{auditoriaError}</p>
            {:else if auditoriaEventos.length === 0}
                <p class="rounded-lg bg-slate-50 px-3 py-6 text-center text-sm text-slate-500">
                    Este DARFE todavía no tiene eventos de auditoría.
                </p>
            {:else}
                <ol class="relative space-y-3 border-l border-slate-200 pl-5" aria-label="Eventos de auditoría">
                    {#each auditoriaEventos as evento (evento.id)}
                        <li class="relative">
                            <span
                                class="absolute -left-[26px] top-2 h-2.5 w-2.5 rounded-full ring-4 ring-white {claseAccion(
                                    evento.accion
                                )}"
                                aria-hidden="true"
                            ></span>
                            <div class="rounded-lg border border-slate-200 bg-white p-3">
                                <div class="flex flex-wrap items-start justify-between gap-2">
                                    <div class="min-w-0">
                                        <p class="text-sm font-medium text-slate-800">
                                            {etiquetaAccion(evento.accion)}
                                        </p>
                                        <p class="mt-0.5 text-xs text-slate-500">
                                            {resumenEvento(evento)}
                                        </p>
                                    </div>
                                    <time
                                        class="whitespace-nowrap text-xs text-slate-500"
                                        datetime={evento.ocurrido_en}
                                    >
                                        {fechaHoraAuditoria(evento.ocurrido_en)}
                                    </time>
                                </div>

                                <div class="mt-2 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-slate-500">
                                    <span class="font-medium text-slate-700">
                                        {evento.actor?.nombre ?? 'Sistema'}
                                    </span>
                                    {#if evento.actor?.correo}
                                        <span>· {evento.actor.correo}</span>
                                    {/if}
                                    {#if evento.ip}
                                        <span
                                            class="inline-flex items-center rounded bg-slate-100 px-1.5 py-0.5 font-mono text-[11px] text-slate-600"
                                        >
                                            IP {evento.ip}
                                        </span>
                                    {/if}
                                    {#if evento.resultado !== 'EXITO'}
                                        <span class="insignia bg-rose-100 text-rose-700">
                                            {evento.resultado}
                                        </span>
                                    {/if}
                                </div>

                                {#if camposEvento(evento).length > 0}
                                    <div class="mt-2 overflow-x-auto rounded-md border border-slate-100">
                                        <table class="w-full text-xs">
                                            <thead class="bg-slate-50 text-left text-slate-500">
                                                <tr>
                                                    <th scope="col" class="px-2 py-1.5 font-medium">Campo</th>
                                                    <th scope="col" class="px-2 py-1.5 font-medium">Antes</th>
                                                    <th scope="col" class="px-2 py-1.5 font-medium">Después</th>
                                                </tr>
                                            </thead>
                                            <tbody>
                                                {#each camposEvento(evento) as cambio}
                                                    <tr class="border-t border-slate-100 align-top">
                                                        <td class="px-2 py-1.5 font-medium text-slate-700">
                                                            {etiquetaCampo(cambio.campo)}
                                                        </td>
                                                        <td class="max-w-64 px-2 py-1.5 text-slate-500">
                                                            {valorAuditoria(cambio.campo, cambio.anterior)}
                                                        </td>
                                                        <td class="max-w-64 px-2 py-1.5 text-slate-700">
                                                            {valorAuditoria(cambio.campo, cambio.nuevo)}
                                                        </td>
                                                    </tr>
                                                {/each}
                                            </tbody>
                                        </table>
                                    </div>
                                {:else if evento.accion === 'darfes.editar'}
                                    {#if detalleCamposDisponible(evento)}
                                        <p class="mt-2 rounded-md bg-slate-50 px-2 py-1.5 text-xs text-slate-500">
                                            No se modificó ningún campo.
                                        </p>
                                    {:else}
                                        <p class="mt-2 rounded-md bg-slate-50 px-2 py-1.5 text-xs text-slate-500">
                                            La edición se registró antes de habilitar el detalle por campo.
                                        </p>
                                    {/if}
                                {/if}
                            </div>
                        </li>
                    {/each}
                </ol>
            {/if}

            <div class="flex justify-end">
                <button class="btn-primario" type="button" onclick={cerrarAuditoria}>Cerrar</button>
            </div>
        </div>
    </Modal>
{/if}
