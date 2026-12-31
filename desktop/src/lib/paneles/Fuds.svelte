<script lang="ts">
    import { onDestroy, onMount } from 'svelte';
    import { fudApi as api } from '../fudApi';
    import { api as apiServidor } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Icono from '../Icono.svelte';
    import Modal from '../Modal.svelte';
    import Paginacion from '../Paginacion.svelte';
    import { totalPaginas } from '../paginacion';
    import { invokeBinario, invokeRecibirBinario } from '../ipcBinario';
    import { PAISES } from '../paises';
    import { MUNICIPIOS_PUEBLA } from '../municipiosPuebla';

    const TAMANO = 20;
    const TAMANO_MAXIMO_ARCHIVO = 10 * 1024 * 1024;
    const MIMES_ARCHIVO_PERMITIDOS = [
        'application/pdf',
        'image/png',
        'image/jpeg',
        'image/webp',
        'image/gif'
    ];
    const ACEPTAR_ARCHIVOS = MIMES_ARCHIVO_PERMITIDOS.join(',');

    type Pestana = 'fuds' | 'designaciones' | 'asesores' | 'registro' | 'historial';

    type EstadoFud = {
        configurada: boolean;
        fuera_de_linea: boolean;
        pendientes: number;
        conflictos: number;
        ultimo_error: string | null;
        ultima_sync: string | null;
    };

    type ResultadoSyncFud = EstadoFud & { sincronizados: number };

    type VistaEstadoFud = {
        clave: 'en-linea' | 'sin-conexion' | 'sin-configurar' | 'pendiente' | 'conflicto' | 'error';
        etiqueta: string;
        clases: string;
        descripcion: string;
    };

    // ------------------------------------------------------------------
    // Tipos de datos de la API
    // ------------------------------------------------------------------

    type FilaFud = {
        id: number;
        unico: string | null;
        folioFUD: string | null;
        registro: string | null;
        registro_clave: string | null;
        fecha: string | null;
        nombre_completo: string | null;
        curp: string | null;
        sexo: string | null;
        edad_victima: string | number | null;
        tipo_victima: string | null;
        municipio: string | null;
        carpeta: string | null;
        delito: string | null;
        asesor: string | null;
        registrado_por: string | null;
        status: boolean | number | null;
        created_at: string | null;
    };

    type DocumentoFud = {
        id: number;
        name: string | null;
        file_path: string | null;
        nombre_doc: string | null;
        comentario: string | null;
        created_at: string | null;
        tiene_archivo?: boolean;
        archivo_mime?: string | null;
        archivo_tamano?: number | null;
        previsualizable?: boolean;
        archivo_nombre?: string | null;
    };

    type RespuestaArchivoDocumento = {
        id: number;
        fud_id: number;
        nombre: string | null;
        mime: string | null;
        tamano: number | null;
        contenido_base64: string;
        previsualizable: boolean;
    };

    type ArchivoDoc = {
        id: string;
        archivo: File;
        nombre: string;
        tamano: number;
        mime: string;
    };

    type VistaPreviaDocumento = {
        url: string;
        nombre: string;
        mime: string;
        tamano: number | null;
    };

    const COLUMNAS_FUDS = [
        { clave: 'unico', etiqueta: 'Único' },
        { clave: 'folioFUD', etiqueta: 'Folio FUD' },
        { clave: 'registro', etiqueta: 'Registro' },
        { clave: 'victima', etiqueta: 'Víctima' },
        { clave: 'sexo', etiqueta: 'Sexo' },
        { clave: 'edad', etiqueta: 'Edad' },
        { clave: 'fecha', etiqueta: 'Fecha' },
        { clave: 'municipio', etiqueta: 'Municipio' },
        { clave: 'carpeta', etiqueta: 'Carpeta' },
        { clave: 'asesor', etiqueta: 'Asesor' },
        { clave: 'registrado_por', etiqueta: 'Registrado por' }
    ] as const;

    type ClaveColumnaFuds = (typeof COLUMNAS_FUDS)[number]['clave'];
    const CLAVES_COLUMNAS_FUDS: readonly ClaveColumnaFuds[] = COLUMNAS_FUDS.map(
        (columna) => columna.clave
    );

    const COLUMNAS_DES = [
        { clave: 'fud', etiqueta: 'FUD' },
        { clave: 'victima', etiqueta: 'Víctima' },
        { clave: 'asesor', etiqueta: 'Asesor' },
        { clave: 'fecha', etiqueta: 'Fecha' },
        { clave: 'asunto', etiqueta: 'Asunto' },
        { clave: 'oficio', etiqueta: 'Oficio SAJ' },
        { clave: 'reg_oficialia', etiqueta: 'Registro de oficialía' },
        { clave: 'estatus', etiqueta: 'Estatus' }
    ] as const;

    type ClaveColumnaDes = (typeof COLUMNAS_DES)[number]['clave'];
    const CLAVES_COLUMNAS_DES: readonly ClaveColumnaDes[] = COLUMNAS_DES.map(
        (columna) => columna.clave
    );

    const COLUMNAS_ASES = [
        { clave: 'nombre', etiqueta: 'Nombre' },
        { clave: 'correo', etiqueta: 'Correo' },
        { clave: 'telefono', etiqueta: 'Teléfono' },
        { clave: 'sexo', etiqueta: 'Sexo' },
        { clave: 'estatus', etiqueta: 'Estatus' },
        { clave: 'comentario', etiqueta: 'Comentario' }
    ] as const;

    type ClaveColumnaAses = (typeof COLUMNAS_ASES)[number]['clave'];
    const CLAVES_COLUMNAS_ASES: readonly ClaveColumnaAses[] = COLUMNAS_ASES.map(
        (columna) => columna.clave
    );

    const CLAVE_COLUMNAS_FUDS = 'custodia.fud.columnas.fuds';
    const CLAVE_COLUMNAS_DES = 'custodia.fud.columnas.designaciones';
    const CLAVE_COLUMNAS_ASES = 'custodia.fud.columnas.asesores';

    const CLAVE_FILTROS_FUDS = 'custodia.fud.filtros.fuds';
    const CLAVE_FILTROS_DES = 'custodia.fud.filtros.designaciones';
    const CLAVE_FILTROS_ASES = 'custodia.fud.filtros.asesores';

    const CAMPOS_FILA_REGISTRO = [
        'id',
        'tt',
        'FolioFUD',
        'sexocol2',
        'Oficio_archivo',
        'nombrevictima',
        'numeroexpediente',
        'REGISTRO',
        'tipodevictima',
        'tipvictima',
        'oficio_reg',
        'delitovictima',
        'DREGISTRO',
        'carpetadb',
        'MinisterioPublico',
        'SEXOABODADO',
        'oficiomp',
        'unidadespecializada',
        'fechaoficiomp1',
        'formula',
        'formula1',
        'fechaoficiomp',
        'dependenciamp',
        'fechamemo',
        'memoatencion',
        'determinacionmp',
        'cargomp',
        'memodireccion',
        'nombredelfamiliar',
        'numerodedictamen',
        'info_gob',
        'SEMANAL',
        'MEDIDORES',
        'DEPENDENCIA',
        'MP',
        'DH',
        'sem',
        'ARCHIVADO',
        'Memoentregado',
        'EDAD',
        'GRUPOS',
        'MUNICIPIO',
        'grupos_e',
        'periodistas',
        'reg',
        'periodistas_1',
        'Indigena',
        'Migrante',
        'discapa',
        'Express',
        'AnioExpediente',
        'CONTROLR',
        'CURPSOLI',
        'QRCURPSOLI',
        'FECHAREGISTRO',
        'ORDER',
        'HOJAS',
        'RENAVI',
        'CEDAVIM'
    ] as const;

    type CampoTablaRegistro = (typeof CAMPOS_FILA_REGISTRO)[number];
    type ValorRegistro = string | number | null;
    type FilaRegistro = { id_db: number } & Record<CampoTablaRegistro, ValorRegistro>;

    type SeguimientoReg = {
        id: number;
        fecha: string | null;
        tipo: string | null;
        comentario: string | null;
        adscrip: number | null;
        usuario_nombre: string | null;
    };

    type CampoRegistro =
        | 'nombredelfamiliar'
        | 'CURPSOLI'
        | 'fechamemo'
        | 'memoatencion'
        | 'ORDER'
        | 'SEMANAL'
        | 'QRCURPSOLI'
        | 'determinacionmp'
        | 'nombrevictima'
        | 'tt'
        | 'FolioFUD'
        | 'EDAD'
        | 'sexocol2'
        | 'tipodevictima'
        | 'delitovictima'
        | 'MUNICIPIO'
        | 'Express'
        | 'reg'
        | 'MinisterioPublico'
        | 'cargomp'
        | 'oficiomp'
        | 'carpetadb'
        | 'fechaoficiomp'
        | 'SEXOABODADO'
        | 'unidadespecializada'
        | 'dependenciamp'
        | 'GRUPOS'
        | 'grupos_e'
        | 'periodistas_1'
        | 'periodistas'
        | 'Indigena'
        | 'Migrante'
        | 'discapa'
        | 'id'
        | 'AnioExpediente'
        | 'CONTROLR'
        | 'REGISTRO'
        | 'memodireccion'
        | 'numerodedictamen'
        | 'oficio_reg'
        | 'FECHAREGISTRO'
        | 'sem'
        | 'info_gob'
        | 'MP'
        | 'DH'
        | 'ARCHIVADO'
        | 'HOJAS'
        | 'RENAVI'
        | 'CEDAVIM';

    type TipoCampoRegistro = 'texto' | 'area' | 'numero' | 'fecha' | 'email' | 'select';

    type DefinicionCampoRegistro = {
        clave: CampoRegistro;
        etiqueta: string;
        tipo?: TipoCampoRegistro;
        opciones?: readonly { valor: string; etiqueta: string }[];
        ancho?: string;
        placeholder?: string;
        requerido?: boolean;
        soloAdmin?: boolean;
    };

    type SeccionRegistro = {
        id: 'solicitante' | 'victima' | 'autoridad' | 'grupos' | 'registro';
        titulo: string;
        corto: string;
        descripcion: string;
        campos: DefinicionCampoRegistro[];
    };

    type SeccionRegId = SeccionRegistro['id'] | 'seguimiento' | 'formatos' | 'documentos';

    const OPCIONES_ORDER = [
        { valor: 'Víctima', etiqueta: 'Víctima' },
        { valor: 'Familiar o persona de confianza', etiqueta: 'Familiar o persona de confianza' },
        { valor: 'MP', etiqueta: 'MP' }
    ] as const;
    const OPCIONES_SOLICITANTE = [
        { valor: '1', etiqueta: 'Víctima' },
        { valor: '2', etiqueta: 'Representante legal' },
        { valor: '3', etiqueta: 'Familiar o persona de confianza' },
        { valor: '4', etiqueta: 'Servidor/a público/a o autoridad' }
    ] as const;
    const OPCIONES_SEXO = [
        { valor: 'Hombre', etiqueta: 'Hombre' },
        { valor: 'Mujer', etiqueta: 'Mujer' }
    ] as const;
    const OPCIONES_TIPO_VICTIMA = [
        { valor: '1', etiqueta: 'Víctima Directa' },
        { valor: '2', etiqueta: 'Víctima Indirecta' },
        { valor: '3', etiqueta: 'Víctima Potencial' }
    ] as const;
    const OPCIONES_PAIS = PAISES.map((pais) => ({ valor: pais, etiqueta: pais }));
    const OPCIONES_MUNICIPIOS_PUEBLA = [
        ...MUNICIPIOS_PUEBLA.map((municipio) => ({ valor: municipio, etiqueta: municipio })),
        { valor: 'Otro', etiqueta: 'Otro' }
    ] as const;
    const OPCIONES_MESES = [
        { valor: 'ENE', etiqueta: 'ENE' },
        { valor: 'FEB', etiqueta: 'FEB' },
        { valor: 'MAR', etiqueta: 'MAR' },
        { valor: 'ABR', etiqueta: 'ABR' },
        { valor: 'MAY', etiqueta: 'MAY' },
        { valor: 'JUN', etiqueta: 'JUN' },
        { valor: 'JUL', etiqueta: 'JUL' },
        { valor: 'AGO', etiqueta: 'AGO' },
        { valor: 'SEP', etiqueta: 'SEP' },
        { valor: 'OCT', etiqueta: 'OCT' },
        { valor: 'NOV', etiqueta: 'NOV' },
        { valor: 'DIC', etiqueta: 'DIC' }
    ] as const;
    const OPCIONES_MP = [{ valor: 'MP', etiqueta: 'MP' }] as const;
    const OPCIONES_DH = [{ valor: 'DH', etiqueta: 'DH' }] as const;

    const SECCIONES_REGISTRO: SeccionRegistro[] = [
        {
            id: 'solicitante',
            titulo: 'Solicitante',
            corto: 'Solicitante',
            descripcion: 'Datos de la persona solicitante y del memorial.',
            campos: [
                { clave: 'nombredelfamiliar', etiqueta: 'Nombre del solicitante' },
                { clave: 'CURPSOLI', etiqueta: 'CURP del solicitante' },
                {
                    clave: 'fechamemo',
                    etiqueta: 'Fecha del memorial',
                    placeholder: '01 de enero de 2026',
                    requerido: true
                },
                { clave: 'ORDER', etiqueta: 'Orden', tipo: 'select', opciones: OPCIONES_ORDER, requerido: true },
                { clave: 'SEMANAL', etiqueta: 'Correo SEMANAL', tipo: 'email' },
                {
                    clave: 'memoatencion',
                    etiqueta: 'Memoria de atención',
                    tipo: 'area',
                    ancho: 'sm:col-span-2 lg:col-span-3',
                    requerido: true
                },
                {
                    clave: 'QRCURPSOLI',
                    etiqueta: 'Zona/área QRCURPSOLI',
                    tipo: 'area',
                    ancho: 'sm:col-span-2'
                },
                {
                    clave: 'determinacionmp',
                    etiqueta: 'Determinación del MP',
                    tipo: 'area',
                    ancho: 'sm:col-span-2'
                }
            ]
        },
        {
            id: 'victima',
            titulo: 'Víctima',
            corto: 'Víctima',
            descripcion: 'Datos de la víctima u ofendido.',
            campos: [
                { clave: 'nombrevictima', etiqueta: 'Nombre de la víctima' },
                { clave: 'tt', etiqueta: 'CURP', requerido: true },
                { clave: 'FolioFUD', etiqueta: 'Folio FUD' },
                { clave: 'EDAD', etiqueta: 'Edad', tipo: 'numero', requerido: true },
                {
                    clave: 'sexocol2',
                    etiqueta: 'Sexo',
                    tipo: 'select',
                    opciones: OPCIONES_SEXO,
                    requerido: true
                },
                {
                    clave: 'tipodevictima',
                    etiqueta: 'Tipo de víctima',
                    tipo: 'select',
                    opciones: OPCIONES_TIPO_VICTIMA,
                    requerido: true
                },
                { clave: 'delitovictima', etiqueta: 'Delito', requerido: true },
                { clave: 'MUNICIPIO', etiqueta: 'Municipio', requerido: true },
                { clave: 'Express', etiqueta: 'Correo Express', tipo: 'email' },
                { clave: 'reg', etiqueta: 'Área/reg', tipo: 'area', ancho: 'sm:col-span-2' }
            ]
        },
        {
            id: 'autoridad',
            titulo: 'Autoridad',
            corto: 'Autoridad',
            descripcion: 'Datos de la autoridad ministerial.',
            campos: [
                { clave: 'MinisterioPublico', etiqueta: 'Ministerio Público' },
                { clave: 'cargomp', etiqueta: 'Cargo del MP' },
                { clave: 'oficiomp', etiqueta: 'Oficio del MP' },
                { clave: 'carpetadb', etiqueta: 'Carpeta' },
                { clave: 'fechaoficiomp', etiqueta: 'Fecha del oficio MP' },
                {
                    clave: 'SEXOABODADO',
                    etiqueta: 'Sexo del abogado',
                    tipo: 'select',
                    opciones: OPCIONES_SEXO,
                    requerido: true
                },
                {
                    clave: 'unidadespecializada',
                    etiqueta: 'Unidad especializada',
                    tipo: 'area',
                    ancho: 'sm:col-span-2'
                },
                {
                    clave: 'dependenciamp',
                    etiqueta: 'Dependencia del MP',
                    tipo: 'area',
                    ancho: 'sm:col-span-2'
                }
            ]
        },
        {
            id: 'grupos',
            titulo: 'Grupos vulnerables',
            corto: 'Grupos vulnerables',
            descripcion: 'Indicadores de grupos en situación de vulnerabilidad.',
            campos: [
                { clave: 'GRUPOS', etiqueta: 'Grupos' },
                { clave: 'grupos_e', etiqueta: 'Grupo etario' },
                { clave: 'periodistas_1', etiqueta: 'Periodistas 1' },
                { clave: 'periodistas', etiqueta: 'Periodistas' },
                { clave: 'Indigena', etiqueta: 'Indígena' },
                { clave: 'Migrante', etiqueta: 'Migrante' },
                { clave: 'discapa', etiqueta: 'Discapacidad' }
            ]
        },
        {
            id: 'registro',
            titulo: 'Registro',
            corto: 'Registro',
            descripcion: 'Datos administrativos del registro.',
            campos: [
                { clave: 'id', etiqueta: 'ID FUD', tipo: 'numero', soloAdmin: true },
                { clave: 'AnioExpediente', etiqueta: 'Año del expediente', tipo: 'numero', soloAdmin: true },
                { clave: 'CONTROLR', etiqueta: 'Control R', tipo: 'numero', soloAdmin: true },
                { clave: 'REGISTRO', etiqueta: 'Registro', tipo: 'numero' },
                { clave: 'memodireccion', etiqueta: 'Memo de dirección' },
                { clave: 'numerodedictamen', etiqueta: 'Número de dictamen' },
                { clave: 'oficio_reg', etiqueta: 'Oficio de registro' },
                { clave: 'FECHAREGISTRO', etiqueta: 'Fecha de registro', tipo: 'fecha' },
                { clave: 'sem', etiqueta: 'Sem' },
                {
                    clave: 'info_gob',
                    etiqueta: 'Info. gobierno',
                    tipo: 'select',
                    opciones: OPCIONES_MESES
                },
                { clave: 'MP', etiqueta: 'MP', tipo: 'select', opciones: OPCIONES_MP },
                { clave: 'DH', etiqueta: 'DH', tipo: 'select', opciones: OPCIONES_DH },
                { clave: 'ARCHIVADO', etiqueta: 'Archivado' },
                { clave: 'HOJAS', etiqueta: 'Hojas', tipo: 'numero' },
                { clave: 'RENAVI', etiqueta: 'RENAVI' },
                { clave: 'CEDAVIM', etiqueta: 'BANAVIM' }
            ]
        }
    ];

    const DEFINICIONES_REGISTRO: DefinicionCampoRegistro[] = SECCIONES_REGISTRO.flatMap(
        (seccion) => seccion.campos
    );
    const ETIQUETAS_REGISTRO = Object.fromEntries(
        DEFINICIONES_REGISTRO.map((campo) => [campo.clave, campo.etiqueta])
    ) as Record<CampoRegistro, string>;
    const CAMPOS_REGISTRO_REQUERIDOS: readonly CampoRegistro[] = [
        'fechamemo',
        'memoatencion',
        'ORDER',
        'tt',
        'EDAD',
        'sexocol2',
        'tipodevictima',
        'delitovictima',
        'MUNICIPIO',
        'SEXOABODADO'
    ];
    const CAMPOS_REGISTRO_NUMERICOS: readonly CampoRegistro[] = [
        'id',
        'EDAD',
        'AnioExpediente',
        'CONTROLR',
        'REGISTRO',
        'HOJAS'
    ];
    const CAMPOS_REGISTRO_DEFECTO_CERO: readonly CampoRegistro[] = [
        'GRUPOS',
        'grupos_e',
        'periodistas_1',
        'periodistas',
        'Indigena',
        'Migrante',
        'discapa',
        'HOJAS'
    ];

    const COLUMNAS_REG = [
        { clave: 'id_db', etiqueta: 'ID' },
        { clave: 'registro', etiqueta: 'Registro' },
        { clave: 'FolioFUD', etiqueta: 'Folio FUD' },
        { clave: 'nombrevictima', etiqueta: 'Víctima' },
        { clave: 'CONTROLR', etiqueta: 'Control R' },
        { clave: 'HOJAS', etiqueta: 'Hojas' },
        { clave: 'RENAVI', etiqueta: 'RENAVI' },
        { clave: 'CEDAVIM', etiqueta: 'BANAVIM' },
        { clave: 'tt', etiqueta: 'CURP' },
        { clave: 'sexocol2', etiqueta: 'Sexo' },
        { clave: 'tipodevictima', etiqueta: 'Tipo de víctima' },
        { clave: 'delitovictima', etiqueta: 'Delito' },
        { clave: 'nombredelfamiliar', etiqueta: 'Solicitante' },
        { clave: 'DREGISTRO', etiqueta: 'Registro (clave)' },
        { clave: 'info_gob', etiqueta: 'Info. gobierno' },
        { clave: 'DEPENDENCIA', etiqueta: 'Dependencia' },
        { clave: 'sem', etiqueta: 'Sem' },
        { clave: 'MUNICIPIO', etiqueta: 'Municipio' },
        { clave: 'id', etiqueta: 'ID FUD' },
        { clave: 'numeroexpediente', etiqueta: 'No. expediente' },
        { clave: 'AnioExpediente', etiqueta: 'Año expediente' },
        { clave: 'DH', etiqueta: 'DH' },
        { clave: 'EDAD', etiqueta: 'Edad' }
    ] as const;

    const FORMATOS_REGISTRO = [
        { clave: 'acuerdo-inicio', etiqueta: 'Acuerdo de Inicio' },
        { clave: 'dictamen', etiqueta: 'Dictamen' },
        { clave: 'acuerdo-registro', etiqueta: 'Acuerdo de Registro' },
        { clave: 'notificacion', etiqueta: 'Notificación' },
        { clave: 'memorandum', etiqueta: 'Memorándum' }
    ] as const;

    type ClaveColumnaReg = (typeof COLUMNAS_REG)[number]['clave'];
    const CLAVES_COLUMNAS_REG: readonly ClaveColumnaReg[] = COLUMNAS_REG.map(
        (columna) => columna.clave
    );
    const CLAVES_COLUMNAS_REG_OCULTAS: readonly ClaveColumnaReg[] = COLUMNAS_REG.slice(8).map(
        (columna) => columna.clave
    );

    const CLAVE_COLUMNAS_REG = 'custodia.fud.columnas.registros';
    const CLAVE_FILTROS_REG = 'custodia.fud.filtros.registros';
    const CLAVE_FILTROS_REG_COLUMNAS = 'custodia.fud.filtros.registros.columnas';
    const ANIOS_REGISTRO: readonly string[] = Array.from(
        { length: Math.max(1, new Date().getFullYear() - 2021 + 1) },
        (_, indice) => String(2021 + indice)
    );

    type FiltrosReg = {
        buscar: string;
        con_registro: string;
        info_gob: string;
        controlr: string;
        municipio: string;
        numeroexpediente_desde: string;
        numeroexpediente_hasta: string;
        anio_expediente: string;
        tipodevictima: string;
        sexo: string;
    };

    type FiltrosFuds = {
        year: string;
        edad_min: string;
        edad_max: string;
        sexo_victima: string;
        tipovictima: string;
        municipio_hechos: string;
        delito: string;
        asesor: string;
        fecha_desde: string;
        fecha_hasta: string;
        con_documentos: string;
        con_asesor: string;
    };

    type FiltrosDes = {
        status: string;
        asunto: string;
        asesor: string;
        fecha_desde: string;
        fecha_hasta: string;
        enviado: string;
    };

    type FiltrosAses = {
        status: string;
        sexo: string;
        con_designaciones: string;
    };

    type Asesor = {
        id: number;
        tempid: string | number | null;
        nombre: string | null;
        correo: string | null;
        telefono: string | null;
        sexo: boolean | number | null;
        status: number | boolean | null;
        comentario: string | null;
        created_at: string | null;
    };

    type HistoAyuda = {
        id: number;
        fud_id: number | null;
        fecha: string | null;
        tipo_ayuda: string | null;
        delegacion: string | null;
        ambito: string | null;
        costo: number | string | null;
        estatus: string | null;
        nombre: string | null;
        parentesco: string | null;
        comentario: string | null;
        observaciones: string | null;
        folio: number | string | null;
        no_expediente_ts: string | null;
        nombre_iniciales: string | null;
        nombre_victima: string | null;
        sexo: string | null;
        edad: number | string | null;
        delito: string | null;
        municipio: string | null;
        tipo_victima: string | null;
        modalidad: string | null;
        psicologa: string | null;
        fud_unico?: string | null;
        fud_folio?: string | null;
        victima_nombre?: string | null;
        usuario_nombre?: string | null;
    };

    type FudOpcionHist = {
        id: number;
        unico?: string | null;
        folioFUD?: string | null;
        nombre_completo?: string | null;
        nombre_victima?: string | null;
        apellido1_victima?: string | null;
        apellido2_victima?: string | null;
        sexo_victima?: string | null;
        edad_victima?: string | number | null;
        municipio_victima?: string | null;
        municipio_hechos?: string | null;
        municipio?: string | null;
        tipovictima?: string | number | null;
    };

    type OpcionesHist = {
        delegaciones: string[];
        ayudas: { tipo: string; nombre: string }[];
    };

    type FilaDesignacion = {
        id: number;
        fud_id: number;
        unico: string | null;
        victima: string | null;
        asesor: string | null;
        asesor_id: string | number | null;
        fecha: string | null;
        asunto: string | null;
        num_oficio_saj: string | null;
        reg_oficialia: string | null;
        status: boolean | number | null;
        enviado: boolean | number | null;
        servidor_publico_asignado: string | null;
        servidor_publico_reasignado: string | null;
        created_at: string | null;
    };

    type CampoFud =
        | 'fecha'
        | 'folioFUD'
        | 'unico'
        | 'nombre_solicitante'
        | 'apellido1_solicitante'
        | 'apellido2_solicitante'
        | 'correo_solicitante'
        | 'movil_solicitante'
        | 'fijo_solicitante'
        | 'CURP_solicitante'
        | 'otro_solicitante'
        | 'solicitante'
        | 'parentesco'
        | 'cargo'
        | 'dependencia'
        | 'tipovictima'
        | 'nombre_victima'
        | 'apellido1_victima'
        | 'apellido2_victima'
        | 'correo_victima'
        | 'movil_victima'
        | 'fijo_victima'
        | 'curp_victima'
        | 'sexo_victima'
        | 'nacimiento_victima'
        | 'edad_victima'
        | 'rfc_victima'
        | 'estadocivil_victima'
        | 'pais_victima'
        | 'entidad_victima'
        | 'municipio_victima'
        | 'poblacion_victima'
        | 'calle_domi'
        | 'numExt_domi'
        | 'numInt_domi'
        | 'colonia_domi'
        | 'municipio_domi'
        | 'entidad_domi'
        | 'cp_domi'
        | 'tiempo_domi'
        | 'obs_domi'
        | 'dom_hechos'
        | 'fecha_hechos'
        | 'calle_hechos'
        | 'numExt_hechos'
        | 'numInt_hechos'
        | 'colonia_hechos'
        | 'municipio_hechos'
        | 'entidad_hechos'
        | 'cp_hechos'
        | 'relato_hechos'
        | 'carpeta_insti'
        | 'investigacion_insti'
        | 'ministeriopublico_insti'
        | 'delito_insti'
        | 'adscripcion_insti'
        | 'competencia_insti'
        | 'fecha_insti'
        | 'estinvestigacion_insti'
        | 'oficio_insti'
        | 'estatus_insti'
        | 'tipo_proceso_pj'
        | 'delito_proceso_pj'
        | 'juez_pj'
        | 'adscripcion_proceso_pj'
        | 'competencia_pj'
        | 'entidad_competencia_pj'
        | 'proceso_pj'
        | 'estado_gestion_pj'
        | 'oficio_pj'
        | 'fecha_oficio_pj'
        | 'procedimiento_dh'
        | 'autoridad_responsable_dh'
        | 'adscripcion_dh'
        | 'solicitante_dh'
        | 'organismo_solicitante_dh'
        | 'competencia_dh'
        | 'fecha_competencia_dh'
        | 'expediente_dh'
        | 'tipo_resolucion_dh'
        | 'oficio_dh'
        | 'estado_gestion_dh';

    type JsonCampo =
        | 'serMedico_dano'
        | 'fisico_dano'
        | 'psic_dano'
        | 'sexual_dano'
        | 'econo_dano'
        | 'patri_dano'
        | 'otro_dano'
        | 'agresor'
        | 'grupos'
        | 'familia'
        | 'redescontex'
        | 'contexto'
        | 'plan_indi';

    type TipoCampoFud = 'texto' | 'fecha' | 'area' | 'sexo' | 'si_no' | 'select';

    type DefinicionCampoFud = {
        clave: CampoFud;
        etiqueta: string;
        tipo?: TipoCampoFud;
        ancho?: string;
        placeholder?: string;
        opciones?: readonly { valor: string; etiqueta: string }[];
    };

    type SeccionFud = {
        id: string;
        titulo: string;
        corto: string;
        descripcion?: string;
        campos: DefinicionCampoFud[];
    };

    type DefinicionJson = { clave: JsonCampo; etiqueta: string };

    const SECCIONES_FUD: SeccionFud[] = [
        {
            id: 'generales',
            titulo: 'Datos generales',
            corto: 'Generales',
            descripcion: 'Identificación del formato y fecha de elaboración.',
            campos: [
                { clave: 'fecha', etiqueta: 'Fecha', tipo: 'fecha' },
                { clave: 'folioFUD', etiqueta: 'Folio FUD', placeholder: 'Folio interno del FUD' },
                {
                    clave: 'unico',
                    etiqueta: 'Único',
                    placeholder: 'Automático si se deja vacío'
                }
            ]
        },
        {
            id: 'solicitante',
            titulo: 'Solicitante',
            corto: 'Solicitante',
            descripcion: 'Datos de quien presenta la solicitud.',
            campos: [
                { clave: 'nombre_solicitante', etiqueta: 'Nombre' },
                { clave: 'apellido1_solicitante', etiqueta: 'Apellido Paterno' },
                { clave: 'apellido2_solicitante', etiqueta: 'Apellido Materno' },
                { clave: 'correo_solicitante', etiqueta: 'Correo' },
                { clave: 'movil_solicitante', etiqueta: 'Móvil' },
                { clave: 'fijo_solicitante', etiqueta: 'Fijo' },
                { clave: 'CURP_solicitante', etiqueta: 'CURP' },
                { clave: 'otro_solicitante', etiqueta: 'Otro Dato' },
                {
                    clave: 'solicitante',
                    etiqueta: 'Solicitud presentada por:',
                    tipo: 'select',
                    opciones: OPCIONES_SOLICITANTE,
                    placeholder: 'Seleccione una opción'
                },
                { clave: 'parentesco', etiqueta: 'Parentesco' },
                { clave: 'cargo', etiqueta: 'Cargo' },
                { clave: 'dependencia', etiqueta: 'Dependencia' }
            ]
        },
        {
            id: 'victima',
            titulo: 'Víctima',
            corto: 'Víctima',
            descripcion: 'Datos generales de la víctima u ofendido.',
            campos: [
                {
                    clave: 'tipovictima',
                    etiqueta: 'Tipo de víctima',
                    tipo: 'select',
                    opciones: OPCIONES_TIPO_VICTIMA
                },
                { clave: 'nombre_victima', etiqueta: 'Nombre de la víctima' },
                { clave: 'apellido1_victima', etiqueta: 'Primer apellido de la víctima' },
                { clave: 'apellido2_victima', etiqueta: 'Segundo apellido de la víctima' },
                { clave: 'correo_victima', etiqueta: 'Correo de la víctima' },
                { clave: 'movil_victima', etiqueta: 'Teléfono móvil de la víctima' },
                { clave: 'fijo_victima', etiqueta: 'Teléfono fijo de la víctima' },
                { clave: 'curp_victima', etiqueta: 'CURP de la víctima' },
                { clave: 'sexo_victima', etiqueta: 'Sexo de la víctima', tipo: 'sexo' },
                { clave: 'nacimiento_victima', etiqueta: 'Fecha de nacimiento', tipo: 'fecha' },
                { clave: 'edad_victima', etiqueta: 'Edad' },
                { clave: 'rfc_victima', etiqueta: 'RFC de la víctima' },
                { clave: 'estadocivil_victima', etiqueta: 'Estado civil' },
                {
                    clave: 'pais_victima',
                    etiqueta: 'País',
                    tipo: 'select',
                    opciones: OPCIONES_PAIS
                },
                { clave: 'entidad_victima', etiqueta: 'Entidad federativa' },
                { clave: 'municipio_victima', etiqueta: 'Municipio' },
                { clave: 'poblacion_victima', etiqueta: 'Población' }
            ]
        },
        {
            id: 'domicilio',
            titulo: 'Domicilio de la víctima',
            corto: 'Domicilio',
            descripcion: 'Domicilio actual de la víctima.',
            campos: [
                { clave: 'calle_domi', etiqueta: 'Calle', ancho: 'sm:col-span-2' },
                { clave: 'numExt_domi', etiqueta: 'Número exterior' },
                { clave: 'numInt_domi', etiqueta: 'Número interior' },
                { clave: 'colonia_domi', etiqueta: 'Colonia' },
                { clave: 'municipio_domi', etiqueta: 'Municipio' },
                { clave: 'entidad_domi', etiqueta: 'Entidad federativa' },
                { clave: 'cp_domi', etiqueta: 'Código postal' },
                { clave: 'tiempo_domi', etiqueta: 'Tiempo de residencia' },
                {
                    clave: 'obs_domi',
                    etiqueta: 'Observaciones del domicilio',
                    tipo: 'area',
                    ancho: 'sm:col-span-2 lg:col-span-3'
                }
            ]
        },
        {
            id: 'hechos',
            titulo: 'Hechos',
            corto: 'Hechos',
            descripcion: 'Lugar, fecha y relato de los hechos.',
            campos: [
                { clave: 'dom_hechos', etiqueta: '¿Ocurrió en el domicilio?', tipo: 'si_no' },
                { clave: 'fecha_hechos', etiqueta: 'Fecha de los hechos', tipo: 'fecha' },
                { clave: 'calle_hechos', etiqueta: 'Calle', ancho: 'sm:col-span-2' },
                { clave: 'numExt_hechos', etiqueta: 'Número exterior' },
                { clave: 'numInt_hechos', etiqueta: 'Número interior' },
                { clave: 'colonia_hechos', etiqueta: 'Colonia' },
                {
                    clave: 'municipio_hechos',
                    etiqueta: 'Municipio',
                    tipo: 'select',
                    opciones: OPCIONES_MUNICIPIOS_PUEBLA,
                    placeholder: 'Seleccione un municipio'
                },
                { clave: 'entidad_hechos', etiqueta: 'Entidad federativa' },
                { clave: 'cp_hechos', etiqueta: 'Código postal' },
                {
                    clave: 'relato_hechos',
                    etiqueta: 'Relato de los hechos',
                    tipo: 'area',
                    ancho: 'sm:col-span-2 lg:col-span-3'
                }
            ]
        },
        {
            id: 'carpeta',
            titulo: 'Carpeta de investigación',
            corto: 'Carpeta',
            descripcion: 'Datos de la carpeta de investigación.',
            campos: [
                { clave: 'carpeta_insti', etiqueta: 'Carpeta de investigación' },
                { clave: 'investigacion_insti', etiqueta: 'Investigación' },
                { clave: 'ministeriopublico_insti', etiqueta: 'Ministerio Público' },
                { clave: 'delito_insti', etiqueta: 'Delito' },
                { clave: 'adscripcion_insti', etiqueta: 'Adscripción' },
                { clave: 'competencia_insti', etiqueta: 'Competencia' },
                { clave: 'fecha_insti', etiqueta: 'Fecha', tipo: 'fecha' },
                { clave: 'estinvestigacion_insti', etiqueta: 'Estatus de la investigación' },
                { clave: 'oficio_insti', etiqueta: 'No. de oficio' },
                { clave: 'estatus_insti', etiqueta: 'Estatus' }
            ]
        },
        {
            id: 'proceso',
            titulo: 'Proceso penal (Poder Judicial)',
            corto: 'Proceso PJ',
            descripcion: 'Datos del proceso ante el Poder Judicial.',
            campos: [
                { clave: 'tipo_proceso_pj', etiqueta: 'Tipo de proceso' },
                { clave: 'delito_proceso_pj', etiqueta: 'Delito' },
                { clave: 'juez_pj', etiqueta: 'Juez' },
                { clave: 'adscripcion_proceso_pj', etiqueta: 'Adscripción' },
                { clave: 'competencia_pj', etiqueta: 'Competencia' },
                { clave: 'entidad_competencia_pj', etiqueta: 'Entidad de competencia' },
                { clave: 'proceso_pj', etiqueta: 'No. de proceso' },
                { clave: 'estado_gestion_pj', etiqueta: 'Estado de gestión' },
                { clave: 'oficio_pj', etiqueta: 'No. de oficio' },
                { clave: 'fecha_oficio_pj', etiqueta: 'Fecha del oficio', tipo: 'fecha' }
            ]
        },
        {
            id: 'dh',
            titulo: 'Derechos humanos',
            corto: 'DH',
            descripcion: 'Actuaciones ante organismos de derechos humanos.',
            campos: [
                { clave: 'procedimiento_dh', etiqueta: 'Procedimiento' },
                { clave: 'autoridad_responsable_dh', etiqueta: 'Autoridad responsable' },
                { clave: 'adscripcion_dh', etiqueta: 'Adscripción' },
                { clave: 'solicitante_dh', etiqueta: 'Solicitante' },
                { clave: 'organismo_solicitante_dh', etiqueta: 'Organismo solicitante' },
                { clave: 'competencia_dh', etiqueta: 'Competencia' },
                { clave: 'fecha_competencia_dh', etiqueta: 'Fecha de competencia', tipo: 'fecha' },
                { clave: 'expediente_dh', etiqueta: 'Expediente' },
                { clave: 'tipo_resolucion_dh', etiqueta: 'Tipo de resolución' },
                { clave: 'oficio_dh', etiqueta: 'No. de oficio' },
                { clave: 'estado_gestion_dh', etiqueta: 'Estado de gestión' }
            ]
        }
    ];

    const CAMPOS_TEXTO: CampoFud[] = SECCIONES_FUD.flatMap((seccion) =>
        seccion.campos.map((campo) => campo.clave)
    );

    const CAMPOS_JSON: DefinicionJson[] = [
        { clave: 'serMedico_dano', etiqueta: 'Daño médico' },
        { clave: 'fisico_dano', etiqueta: 'Daño físico' },
        { clave: 'psic_dano', etiqueta: 'Daño psicológico' },
        { clave: 'sexual_dano', etiqueta: 'Daño sexual' },
        { clave: 'econo_dano', etiqueta: 'Daño económico' },
        { clave: 'patri_dano', etiqueta: 'Daño patrimonial' },
        { clave: 'otro_dano', etiqueta: 'Otro daño' },
        { clave: 'agresor', etiqueta: 'Agresor' },
        { clave: 'grupos', etiqueta: 'Grupos' },
        { clave: 'familia', etiqueta: 'Familia' },
        { clave: 'redescontex', etiqueta: 'Redes de contexto' },
        { clave: 'contexto', etiqueta: 'Contexto' },
        { clave: 'plan_indi', etiqueta: 'Plan individual' }
    ];

    // Límites varchar de la tabla fuds; evita que PostgreSQL rechace el guardado.
    const LONGITUDES_TEXTO_FUD: Partial<Record<CampoFud, number>> = {
        folioFUD: 191,
        unico: 40,
        nombre_solicitante: 50,
        apellido1_solicitante: 50,
        apellido2_solicitante: 50,
        correo_solicitante: 50,
        movil_solicitante: 100,
        fijo_solicitante: 50,
        CURP_solicitante: 50,
        otro_solicitante: 200,
        parentesco: 150,
        cargo: 150,
        dependencia: 191,
        tipovictima: 50,
        nombre_victima: 200,
        apellido1_victima: 150,
        apellido2_victima: 150,
        correo_victima: 100,
        movil_victima: 10,
        fijo_victima: 10,
        curp_victima: 50,
        sexo_victima: 50,
        edad_victima: 10,
        rfc_victima: 50,
        estadocivil_victima: 50,
        pais_victima: 50,
        entidad_victima: 50,
        municipio_victima: 50,
        poblacion_victima: 50,
        calle_domi: 100,
        numExt_domi: 50,
        numInt_domi: 80,
        colonia_domi: 80,
        municipio_domi: 50,
        entidad_domi: 100,
        cp_domi: 5,
        tiempo_domi: 100,
        obs_domi: 600,
        dom_hechos: 100,
        calle_hechos: 50,
        numExt_hechos: 10,
        numInt_hechos: 10,
        colonia_hechos: 150,
        municipio_hechos: 50,
        entidad_hechos: 50,
        cp_hechos: 10,
        carpeta_insti: 200,
        investigacion_insti: 150,
        ministeriopublico_insti: 200,
        delito_insti: 150,
        adscripcion_insti: 150,
        competencia_insti: 150,
        estinvestigacion_insti: 150,
        oficio_insti: 150,
        estatus_insti: 150,
        tipo_proceso_pj: 150,
        delito_proceso_pj: 150,
        juez_pj: 150,
        adscripcion_proceso_pj: 200,
        competencia_pj: 200,
        entidad_competencia_pj: 150,
        proceso_pj: 150,
        estado_gestion_pj: 150,
        oficio_pj: 150,
        procedimiento_dh: 150,
        autoridad_responsable_dh: 150,
        adscripcion_dh: 200,
        solicitante_dh: 150,
        organismo_solicitante_dh: 150,
        competencia_dh: 150,
        expediente_dh: 150,
        tipo_resolucion_dh: 150,
        oficio_dh: 255,
        estado_gestion_dh: 255
    };

    const ETIQUETAS_TEXTO_FUD = Object.fromEntries(
        SECCIONES_FUD.flatMap((seccion) =>
            seccion.campos.map((campo) => [campo.clave, campo.etiqueta])
        )
    ) as Record<CampoFud, string>;

    const SERVICIOS_MEDICOS: { clave: string; etiqueta: string }[] = [
        { clave: 'gobierno', etiqueta: 'Gobierno estatal' },
        { clave: 'imss', etiqueta: 'IMSS' },
        { clave: 'issste', etiqueta: 'ISSSTE' },
        { clave: 'popular', etiqueta: 'Seguro Popular' },
        { clave: 'privado', etiqueta: 'Seguro Privado' },
        { clave: 'bienestar', etiqueta: 'Becas para el bienestar' },
        { clave: 'pemex', etiqueta: 'PEMEX' },
        { clave: 'sedena', etiqueta: 'SEDENA' },
        { clave: 'semar', etiqueta: 'SEMAR' },
        { clave: 'ninguno', etiqueta: 'Ninguno' }
    ];

    type OpcionConfigJson = { valor: string; etiqueta: string };
    type ConfigCampoJson = {
        ruta: string[];
        etiqueta: string;
        tipo: 'texto' | 'textarea' | 'numero' | 'fecha' | 'radio' | 'checkboxlist';
        opciones?: OpcionConfigJson[];
    };
    type ConfigSubseccionJson = { titulo: string; campos: ConfigCampoJson[] };

    const OPCIONES_SI_NO: OpcionConfigJson[] = [
        { valor: 'Si', etiqueta: 'Sí' },
        { valor: 'No', etiqueta: 'No' }
    ];
    const OPCIONES_BINARIO: OpcionConfigJson[] = [
        { valor: '1', etiqueta: 'Sí' },
        { valor: '0', etiqueta: 'No' }
    ];
    const campoTexto = (ruta: string[], etiqueta: string): ConfigCampoJson => ({
        ruta,
        etiqueta,
        tipo: 'texto'
    });
    const campoArea = (ruta: string[], etiqueta: string): ConfigCampoJson => ({
        ruta,
        etiqueta,
        tipo: 'textarea'
    });
    const campoNumero = (ruta: string[], etiqueta: string): ConfigCampoJson => ({
        ruta,
        etiqueta,
        tipo: 'numero'
    });
    const campoFecha = (ruta: string[], etiqueta: string): ConfigCampoJson => ({
        ruta,
        etiqueta,
        tipo: 'fecha'
    });
    const campoRadio = (
        ruta: string[],
        etiqueta: string,
        opciones: OpcionConfigJson[]
    ): ConfigCampoJson => ({ ruta, etiqueta, tipo: 'radio', opciones });
    const campoLista = (
        ruta: string[],
        etiqueta: string,
        opciones: OpcionConfigJson[]
    ): ConfigCampoJson => ({ ruta, etiqueta, tipo: 'checkboxlist', opciones });

    const SECCIONES_AGRESOR: ConfigSubseccionJson[] = [
        {
            titulo: 'Identificación',
            campos: [
                campoRadio(['ConoceAgresor'], '¿Conoce al agresor?', OPCIONES_SI_NO),
                campoTexto(['tiporelacion'], 'Relación víctima – agresor (a)'),
                campoTexto(['Nombre'], 'Nombre (s) de agresor (a)'),
                campoTexto(['Apellido1'], 'Primer apellido'),
                campoTexto(['Apellido2'], 'Segundo apellido'),
                campoTexto(['Apodo'], 'Apodo'),
                campoFecha(['FechaNacimiento'], 'Fecha de nacimiento'),
                campoNumero(['Edad'], 'Edad'),
                campoTexto(['CURP'], 'CURP'),
                campoTexto(['RFC'], 'RFC'),
                campoTexto(['PaisOrigen'], 'País de origen'),
                campoTexto(['Idioma'], 'Idioma'),
                campoTexto(['DomFederativa'], 'Estado'),
                campoTexto(['EstadoCivil'], 'Estado civil'),
                campoTexto(['Religion'], 'Religión'),
                campoRadio(['LenguaIndigena'], 'Lengua indígena', OPCIONES_SI_NO),
                campoTexto(['Especifique'], 'Especifique'),
                campoRadio(['Sexo'], 'Sexo de agresor', [
                    { valor: 'H', etiqueta: 'Hombre' },
                    { valor: 'M', etiqueta: 'Mujer' }
                ]),
                campoTexto(['TelFijo'], 'Teléfono de casa'),
                campoTexto(['TelMovil'], 'Número de celular'),
                campoRadio(['Pareja'], '¿Son pareja?', OPCIONES_SI_NO),
                campoTexto(['tiporelacion_secundario'], 'Tipo de relación')
            ]
        },
        {
            titulo: 'Domicilio',
            campos: [
                campoRadio(['Domcasa'], '¿Viven en la misma casa?', OPCIONES_SI_NO),
                campoTexto(['DomCalle'], 'Calle'),
                campoTexto(['DomNumInterior'], 'Número interior'),
                campoTexto(['DomNumExterior'], 'Número exterior'),
                campoTexto(['DomColonia'], 'Colonia y/o comunidad'),
                campoTexto(['DomMunicipio'], 'Municipio'),
                campoTexto(['DomFederativa_domi'], 'Entidad federativa'),
                campoTexto(['DomCP'], 'Código postal'),
                campoTexto(['DomTiempo'], 'Tiempo de residir'),
                campoArea(['DomObservaciones'], 'Observaciones'),
                campoTexto(['DomTrabajo'], 'Trabajo actual'),
                campoTexto(['DomEscolaridad'], 'Escolaridad'),
                campoTexto(['DomServicioMedico'], 'Servicio médico'),
                campoRadio(['DomEscribir'], 'Sabe escribir', OPCIONES_SI_NO),
                campoRadio(['DomLeer'], 'Sabe leer', OPCIONES_SI_NO),
                campoArea(['DomDescripcion'], 'Descripción de agresor (a)')
            ]
        },
        {
            titulo: 'Datos complementarios del agresor',
            campos: [
                campoTexto(['DComplPerfil'], 'Perfil agresor'),
                campoTexto(['DComplEco'], 'Datos económicos'),
                campoTexto(['DComplActiv'], 'Actividad que realiza'),
                campoTexto(['DComplFuente'], 'Fuente de ingresos'),
                campoTexto(['DComplIngresos'], 'Ingresos mensuales'),
                campoTexto(['DComplMedico'], 'Servicio médico con el que cuenta'),
                campoTexto(['DComplVivienda'], 'Vivienda'),
                campoTexto(['DComplEducativa'], 'Formación educativa')
            ]
        }
    ];

    const SECCIONES_GRUPOS: ConfigSubseccionJson[] = [
        {
            titulo: 'Niña, niño o adolescente',
            campos: [
                campoRadio(['identificacion'], 'Niña/niño o adolescente', OPCIONES_BINARIO),
                campoTexto(['NombreTutor'], 'Nombre de tutor/a'),
                campoTexto(['Tel'], 'Teléfono'),
                campoArea(['Direccion'], 'Dirección')
            ]
        },
        {
            titulo: 'Violencia contra las mujeres',
            campos: [
                campoRadio(['ViolenciaMujer'], 'Violencia contra las mujeres', OPCIONES_BINARIO),
                campoArea(['Especifique'], 'Especifique tipo de violencia')
            ]
        },
        {
            titulo: 'Persona adulta mayor',
            campos: [
                campoRadio(['PersonaMayor'], 'Persona adulta mayor', OPCIONES_BINARIO),
                campoTexto(['NombreFamiliarMaryo'], 'Nombre de familiar o responsable'),
                campoTexto(['TelefonoMayor'], 'Teléfono'),
                campoArea(['DireccionMayor'], 'Dirección')
            ]
        },
        {
            titulo: 'Persona migrante',
            campos: [
                campoRadio(['PersonaMigrante'], 'Persona migrante', OPCIONES_BINARIO),
                campoTexto(['PaisOrigenMigrante'], 'País de origen'),
                campoTexto(['PaisDestinoMigrante'], 'País de destino'),
                campoRadio(['HablaEspMigrante'], 'Habla español', OPCIONES_BINARIO),
                campoTexto(['IdiomaMigrante'], 'Idioma')
            ]
        },
        {
            titulo: 'Persona con discapacidad',
            campos: [
                campoRadio(['Personavulnerables'], 'Persona con discapacidad', OPCIONES_BINARIO),
                campoTexto(['Tipovulnerables'], 'Tipo'),
                campoTexto(['Dependientevulnerables'], 'Dependiente'),
                campoRadio(['Especificarvulnerables'], 'Especificar', OPCIONES_BINARIO),
                campoTexto(['Nivelvulnerables'], 'Nivel de dependencia')
            ]
        },
        {
            titulo: 'Persona indígena',
            campos: [
                campoRadio(['PersonaIndigena'], 'Persona indígena', OPCIONES_BINARIO),
                campoRadio(['hablaIndigena'], 'Habla español', OPCIONES_BINARIO),
                campoTexto(['LenguaIndigena'], 'Lengua')
            ]
        },
        {
            titulo: 'Persona refugiada o en asilo político',
            campos: [
                campoRadio(['PersonaRefugiada'], 'Persona refugiada o en asilo político', OPCIONES_BINARIO),
                campoTexto(['EspesifiqueRefugiada'], 'Especifique'),
                campoTexto(['OrigenRefugiada'], 'Lugar de origen'),
                campoTexto(['ReceptorRefugiada'], 'Lugar receptor')
            ]
        },
        {
            titulo: 'Persona defensora de derechos humanos',
            campos: [
                campoRadio(['Defensor'], 'Persona defensora de derechos humanos', OPCIONES_BINARIO),
                campoRadio(['PerteneceDefensor'], 'Pertenece a alguna institución', OPCIONES_BINARIO),
                campoTexto(['EspecifiqueDefensor'], 'Especifique')
            ]
        },
        {
            titulo: 'Persona periodista',
            campos: [
                campoRadio(['Periodista'], 'Persona periodista', OPCIONES_BINARIO),
                campoTexto(['NombrePeriodista'], 'Nombre del medio informativo'),
                campoTexto(['TipoPeriodista'], 'Tipo del medio informativo')
            ]
        },
        {
            titulo: 'Persona en situación de calle',
            campos: [
                campoRadio(['Calle'], 'Persona en situación de calle', OPCIONES_BINARIO),
                campoArea(['EspecifiqueCalle'], 'Especifique')
            ]
        },
        {
            titulo: 'Persona privada de la libertad',
            campos: [
                campoRadio(['Libertad'], 'Persona privada de la libertad', OPCIONES_BINARIO),
                campoArea(['EspecifiqueLibertad'], 'Especifique')
            ]
        },
        {
            titulo: 'Otras características o condiciones de vulnerabilidad',
            campos: [
                campoRadio(['Vulnerabilidad'], 'Vulnerabilidad', OPCIONES_BINARIO),
                campoRadio(
                    ['institucionVulnerabilidad'],
                    'Pertenece a alguna institución',
                    OPCIONES_BINARIO
                ),
                campoTexto(['EspecifiqueVulnerabilidad'], 'Especifique'),
                campoRadio(
                    ['vulnerable'],
                    '¿Considera que el hecho victimizante tiene relación directa con el grupo identificado?',
                    OPCIONES_BINARIO
                ),
                campoArea(['pqvulnerable'], '¿Por qué?')
            ]
        }
    ];

    const SECCIONES_CONTEXTO: ConfigSubseccionJson[] = [
        {
            titulo: 'Situación económica',
            campos: [
                campoTexto(['opc1'], '¿La víctima trabaja o es dependiente económico?'),
                campoTexto(['opc2'], '¿Se le puede contactar en el lugar de trabajo?'),
                campoTexto(['opc3'], 'Domicilio y teléfono de contacto en su trabajo'),
                campoTexto(['opc4'], '¿Víctima y agresor/a trabajan juntos?'),
                campoTexto(
                    ['opc5'],
                    '¿Víctima y agresor/a comparten negocio, propiedades, cuenta de ahorros o deudas?'
                ),
                campoTexto(['opc6'], 'Describa'),
                campoArea(['obserb'], 'En caso de existir déficit ¿cómo se solventa?')
            ]
        },
        {
            titulo: 'Consumo semanal',
            campos: [
                campoNumero(['ConsumoSemanal', 'Leche'], 'Leche'),
                campoNumero(['ConsumoSemanal', 'Café'], 'Café'),
                campoNumero(['ConsumoSemanal', 'Carne'], 'Carne'),
                campoNumero(['ConsumoSemanal', 'Pollo'], 'Pollo'),
                campoNumero(['ConsumoSemanal', 'Verduras'], 'Verduras'),
                campoNumero(['ConsumoSemanal', 'Huevo'], 'Huevo'),
                campoNumero(['ConsumoSemanal', 'Pescado'], 'Pescado'),
                campoNumero(['ConsumoSemanal', 'Pastas'], 'Pastas'),
                campoNumero(['ConsumoSemanal', 'Frijoles'], 'Frijoles'),
                campoNumero(['ConsumoSemanal', 'Pan'], 'Pan'),
                campoNumero(['ConsumoSemanal', 'Tortillas'], 'Tortillas'),
                campoNumero(['ConsumoSemanal', 'Frutas'], 'Frutas'),
                campoArea(['cantiComidas'], '¿Cuántas comidas hacen al día?')
            ]
        },
        {
            titulo: 'Vivienda',
            campos: [
                campoRadio(['ContextoVivienda', 'tipo'], 'Tipo', [
                    { valor: 'Casa Sola', etiqueta: 'Casa Sola' },
                    { valor: 'Departamento', etiqueta: 'Departamento' },
                    { valor: 'Vecindad', etiqueta: 'Vecindad' }
                ]),
                campoTexto(['ContextoVivienda', 'tipoobs'], 'Especifique'),
                campoRadio(['ContextoVivienda', 'Tenencia'], 'Tenencia', [
                    { valor: 'Propia', etiqueta: 'Propia' },
                    { valor: 'Rentada', etiqueta: 'Rentada' },
                    { valor: 'Prestada', etiqueta: 'Prestada' }
                ]),
                campoTexto(['ContextoVivienda', 'tenenciaobs'], 'Especifique'),
                campoLista(['ContextoVivienda', 'Servicios'], 'Servicios', [
                    { valor: 'luz', etiqueta: 'Luz Eléctrica' },
                    { valor: 'drenaje', etiqueta: 'Drenaje' },
                    { valor: 'agua', etiqueta: 'Agua Entubada' },
                    { valor: 'letrina', etiqueta: 'Letrina' },
                    { valor: 'pozo', etiqueta: 'Agua de Pozo' }
                ]),
                campoTexto(['ContextoVivienda', 'serviciosobs'], 'Especifique')
            ]
        },
        {
            titulo: 'Construcción',
            campos: [
                campoRadio(['ContextoVivienda', 'Techo'], 'Techo', [
                    { valor: 'Concreto', etiqueta: 'Concreto' },
                    { valor: 'Lamina', etiqueta: 'Lamina' }
                ]),
                campoTexto(['ContextoVivienda', 'techoobs'], 'Especifique'),
                campoRadio(['ContextoVivienda', 'Piso'], 'Piso', [
                    { valor: 'Cemento', etiqueta: 'Cemento' },
                    { valor: 'Tierra', etiqueta: 'Tierra' },
                    { valor: 'Madera', etiqueta: 'Madera' },
                    { valor: 'Loseta', etiqueta: 'Loseta' }
                ]),
                campoTexto(['ContextoVivienda', 'pisoobs'], 'Especifique'),
                campoRadio(['ContextoVivienda', 'Paredes'], 'Paredes', [
                    { valor: 'Block', etiqueta: 'Block' },
                    { valor: 'Ladrillo', etiqueta: 'Ladrillo' },
                    { valor: 'Madera', etiqueta: 'Madera' },
                    { valor: 'Lamina', etiqueta: 'Lamina' }
                ]),
                campoTexto(['ContextoVivienda', 'paredesobs'], 'Especifique'),
                campoNumero(['ContextoVivienda', 'paredDor'], 'No. Dormitorios'),
                campoNumero(['ContextoVivienda', 'paredBa'], 'No. de Baños'),
                campoTexto(['ContextoVivienda', 'paredCo'], 'Cocina (Especifique)')
            ]
        },
        {
            titulo: 'Mobiliario',
            campos: [
                campoNumero(['ContextoMobiliario', 'No de Camas'], 'No. de Camas'),
                campoNumero(['ContextoMobiliario', 'No de literas'], 'No. de literas'),
                campoNumero(['ContextoMobiliario', 'No de petates'], 'No. de petates'),
                campoNumero(['ContextoMobiliario', 'Sillas'], 'Sillas'),
                campoNumero(['ContextoMobiliario', 'Ropero'], 'Ropero'),
                campoNumero(['ContextoMobiliario', 'Closet'], 'Closet'),
                campoNumero(['ContextoMobiliario', 'Estufa'], 'Estufa'),
                campoNumero(['ContextoMobiliario', 'Microondas'], 'Microondas'),
                campoNumero(['ContextoMobiliario', 'Computadora'], 'Computadora'),
                campoNumero(['ContextoMobiliario', 'Automóvil'], 'Automóvil'),
                campoNumero(['ContextoMobiliario', 'Tocador'], 'Tocador'),
                campoNumero(['ContextoMobiliario', 'Comedor'], 'Comedor'),
                campoNumero(['ContextoMobiliario', 'Refrigerador'], 'Refrigerador'),
                campoNumero(['ContextoMobiliario', 'Lavadora'], 'Lavadora'),
                campoNumero(['ContextoMobiliario', 'Radio'], 'Radio'),
                campoNumero(['ContextoMobiliario', 'Librero'], 'Librero'),
                campoNumero(['ContextoMobiliario', 'Secadora de ropa'], 'Secadora de ropa'),
                campoNumero(['ContextoMobiliario', 'Televisión'], 'Televisión'),
                campoNumero(['ContextoMobiliario', 'Sala'], 'Sala'),
                campoNumero(['ContextoMobiliario', 'Otro'], 'Otro')
            ]
        },
        {
            titulo: 'Orientación legal',
            campos: [
                campoRadio(
                    ['OrientacionLegal', 'om1'],
                    '¿Ha recibido asesoría con anterioridad?',
                    OPCIONES_BINARIO
                ),
                campoArea(
                    ['OrientacionLegal', 'om2'],
                    '¿Quién y qué información se le proporcionó?'
                ),
                campoRadio(
                    ['OrientacionLegal', 'om3'],
                    '¿Se le brindó orientación jurídica por parte del personal de CEEAVIPUE?',
                    OPCIONES_BINARIO
                ),
                campoArea(['OrientacionLegal', 'om4'], '¿Qué información se le proporcionó?'),
                campoRadio(
                    ['OrientacionLegal', 'om5'],
                    '¿Desea la designación de un asesor jurídico público?',
                    OPCIONES_BINARIO
                ),
                campoArea(
                    ['OrientacionLegal', 'om6'],
                    '¿Quién y qué información se le proporcionó?'
                )
            ]
        }
    ];

    const SECCIONES_EXTRA = [
        { id: 'agresor', corto: 'Agresor' },
        { id: 'grupos', corto: 'Grupos' },
        { id: 'familia', corto: 'Familia' },
        { id: 'redescontex', corto: 'Redes de contexto' },
        { id: 'contexto', corto: 'Contexto' },
        { id: 'plan_indi', corto: 'Plan individual' }
    ];

    const COLUMNAS_FAMILIA = [
        { clave: 'nom', etiqueta: 'Nombre' },
        { clave: 'par', etiqueta: 'Parentesco' },
        { clave: 'edad', etiqueta: 'Edad' },
        { clave: 'esco', etiqueta: 'Escolaridad' },
        { clave: 'ocup', etiqueta: 'Ocupación' },
        { clave: 'expe', etiqueta: 'Expediente' }
    ];
    const COLUMNAS_REDES = [
        { clave: 'nom', etiqueta: 'Nombre' },
        { clave: 'rela', etiqueta: 'Parentesco' },
        { clave: 'telef', etiqueta: 'Teléfono' },
        { clave: 'dir', etiqueta: 'Dirección' },
        { clave: 'tipo', etiqueta: 'Tipo de apoyo' },
        { clave: 'ref', etiqueta: 'Frecuencia' }
    ];
    const CAMPOS_PLAN = [
        { clave: 'identificacion', etiqueta: 'Necesidad identificada' },
        { clave: 'ambito1', etiqueta: 'Ámbito' },
        { clave: 'MedidaDeAyuda', etiqueta: 'Medida de ayuda' },
        { clave: 'InstitucionQueProporcionar', etiqueta: 'Institución que proporcionará' },
        { clave: 'Observaciones', etiqueta: 'Observaciones' }
    ];
    const AMBITOS_PLAN = [
        'Médico',
        'Mental',
        'Abastecimiento',
        'Alojamiento',
        'Sexuales',
        'Jurídico',
        'Funerarios',
        'Laborales',
        'Escolares',
        'Traslados',
        'Vivienda'
    ];
    const EGRESOS_BASE = [
        'Casa',
        'Luz',
        'Agua',
        'Gas',
        'Teléfono',
        'Transporte',
        'Alimentación',
        'Servicios médicos',
        'Gastos varios'
    ];

    type DanoCampo =
        | 'fisico_dano'
        | 'psic_dano'
        | 'sexual_dano'
        | 'econo_dano'
        | 'patri_dano'
        | 'otro_dano';
    type OpcionDano = { clave: string; etiqueta: string };
    type GrupoDano = { titulo: string; opciones: OpcionDano[] };
    type DanoDefinicion = {
        campo: DanoCampo;
        id: string;
        titulo: string;
        corto: string;
        descripcion: string;
        opcionPrincipal: OpcionDano;
        grupos: GrupoDano[];
    };
    type EstadoDano = { invalido: boolean; seleccionados: Set<string>; descripcion: string };

    const DANOS_FORM: DanoDefinicion[] = [
        {
            campo: 'fisico_dano',
            id: 'dano-fisico',
            titulo: 'Daño físico',
            corto: 'Daño físico',
            descripcion: 'Lesiones físicas y agentes o zonas afectadas.',
            opcionPrincipal: { clave: 'opcFisico', etiqueta: 'Físico' },
            grupos: [
                {
                    titulo: 'Síntomas y tipos',
                    opciones: [
                        { clave: 'opc1', etiqueta: 'Aborto' },
                        { clave: 'opc2', etiqueta: 'Contusión/Hematoma' },
                        { clave: 'opc3', etiqueta: 'Laceración/Abrasión' },
                        { clave: 'opc4', etiqueta: 'Quemadura/Corrosión' },
                        { clave: 'opc5', etiqueta: 'Amputaciones/Avulsión' },
                        { clave: 'opc6', etiqueta: 'Dolor de cabeza' },
                        { clave: 'opc7', etiqueta: 'Luxación/Esguince' },
                        { clave: 'opc8', etiqueta: 'Ninguno' },
                        { clave: 'opc9', etiqueta: 'Cicatrices' },
                        { clave: 'opc10', etiqueta: 'Fractura' },
                        { clave: 'opc11', etiqueta: 'Muerte' },
                        { clave: 'opc12', etiqueta: 'Otros' },
                        { clave: 'opc13', etiqueta: 'Congelamiento' },
                        { clave: 'opc14', etiqueta: 'Herida' }
                    ]
                },
                {
                    titulo: 'Agentes',
                    opciones: [
                        { clave: 'opc15', etiqueta: 'Arma contundente' },
                        { clave: 'opc16', etiqueta: 'Golpes' },
                        { clave: 'opc17', etiqueta: 'Quemaduras' },
                        { clave: 'opc18', etiqueta: 'Arma de fuego' },
                        { clave: 'opc19', etiqueta: 'Parte del Cuerpo' },
                        { clave: 'opc20', etiqueta: 'Otro' },
                        { clave: 'opc21', etiqueta: 'Arma punzocortante' }
                    ]
                },
                {
                    titulo: 'Partes del cuerpo',
                    opciones: [
                        { clave: 'opc22', etiqueta: 'Abdomen' },
                        { clave: 'opc23', etiqueta: 'Cuello' },
                        { clave: 'opc24', etiqueta: 'Glúteos' },
                        { clave: 'opc25', etiqueta: 'Región anal' },
                        { clave: 'opc26', etiqueta: 'Senos' },
                        { clave: 'opc27', etiqueta: 'Cabeza' },
                        { clave: 'opc28', etiqueta: 'Espalda' },
                        { clave: 'opc29', etiqueta: 'Manos' },
                        { clave: 'opc30', etiqueta: 'Región bucal' },
                        { clave: 'opc31', etiqueta: 'Tórax' },
                        { clave: 'opc32', etiqueta: 'Cara' },
                        { clave: 'opc33', etiqueta: 'Extremidades inferiores' },
                        { clave: 'opc34', etiqueta: 'Pelvis' },
                        { clave: 'opc35', etiqueta: 'Región genital' },
                        { clave: 'opc36', etiqueta: 'Otro' },
                        { clave: 'opc37', etiqueta: 'Columna vertebral' },
                        { clave: 'opc38', etiqueta: 'Extremidades superiores' },
                        { clave: 'opc39', etiqueta: 'Pies' },
                        { clave: 'opc40', etiqueta: 'Región ocular' }
                    ]
                }
            ]
        },
        {
            campo: 'psic_dano',
            id: 'dano-psicologico',
            titulo: 'Daño psicológico',
            corto: 'Daño psicológico',
            descripcion: 'Afectación psicológica y emocional.',
            opcionPrincipal: { clave: 'opcPsicologico', etiqueta: 'Psicológico' },
            grupos: [
                {
                    titulo: '',
                    opciones: [
                        { clave: 'opc1', etiqueta: 'Angustia o miedo' },
                        { clave: 'opc2', etiqueta: 'Estrés postraumático' },
                        { clave: 'opc3', etiqueta: 'Problemas nerviosos' },
                        { clave: 'opc4', etiqueta: 'Tristeza o aflicción' },
                        { clave: 'opc5', etiqueta: 'Depresión' },
                        { clave: 'opc6', etiqueta: 'Ideación suicida' },
                        { clave: 'opc7', etiqueta: 'Trastorno de sueño' },
                        { clave: 'opc8', etiqueta: 'Ninguno' },
                        { clave: 'opc9', etiqueta: 'Encopresis' },
                        { clave: 'opc10', etiqueta: 'Intento suicida' },
                        { clave: 'opc11', etiqueta: 'Trastorno de ansiedad' },
                        { clave: 'opc12', etiqueta: 'Otro' },
                        { clave: 'opc13', etiqueta: 'Enuresis' },
                        { clave: 'opc14', etiqueta: 'Pérdida o aumento de apetito' },
                        { clave: 'opc15', etiqueta: 'Trastornos psiquiátricos' }
                    ]
                }
            ]
        },
        {
            campo: 'sexual_dano',
            id: 'dano-sexual',
            titulo: 'Daño sexual',
            corto: 'Daño sexual',
            descripcion: 'Afectación sexual.',
            opcionPrincipal: { clave: 'opcSexual', etiqueta: 'Sexual' },
            grupos: [
                {
                    titulo: '',
                    opciones: [
                        { clave: 'opc1', etiqueta: 'Ardor vaginal' },
                        { clave: 'opc2', etiqueta: 'Embarazo' },
                        { clave: 'opc3', etiqueta: 'Lesión anal' },
                        { clave: 'opc4', etiqueta: 'Lesión vaginal' },
                        { clave: 'opc5', etiqueta: 'Ninguno' },
                        { clave: 'opc6', etiqueta: 'Desgarre' },
                        { clave: 'opc7', etiqueta: 'Infección de transmisión sexual' },
                        { clave: 'opc8', etiqueta: 'Lesión bucal' },
                        { clave: 'opc9', etiqueta: 'Sangrado' },
                        { clave: 'opc10', etiqueta: 'Otro' }
                    ]
                }
            ]
        },
        {
            campo: 'econo_dano',
            id: 'dano-economico',
            titulo: 'Daño económico',
            corto: 'Daño económico',
            descripcion: 'Afectación económica o laboral.',
            opcionPrincipal: { clave: 'opcEconomico', etiqueta: 'Económico' },
            grupos: [
                {
                    titulo: '',
                    opciones: [
                        { clave: 'opc1', etiqueta: 'Dejó de estudiar' },
                        { clave: 'opc2', etiqueta: 'Perdió el empleo' },
                        { clave: 'opc3', etiqueta: 'Imposibilidad para trabajar y/o estudiar' },
                        {
                            clave: 'opc4',
                            etiqueta:
                                'Perdió propiedades por menoscabo en su patrimonio personal o familiar'
                        },
                        { clave: 'opc5', etiqueta: 'No recibe gasto' },
                        { clave: 'opc6', etiqueta: 'Ninguno' },
                        { clave: 'opc7', etiqueta: 'No recibe pensión alimenticia' },
                        { clave: 'opc8', etiqueta: 'Otro' }
                    ]
                }
            ]
        },
        {
            campo: 'patri_dano',
            id: 'dano-patrimonial',
            titulo: 'Daño patrimonial',
            corto: 'Daño patrimonial',
            descripcion: 'Afectación patrimonial.',
            opcionPrincipal: { clave: 'opcPatrimonial', etiqueta: 'Patrimonial' },
            grupos: []
        },
        {
            campo: 'otro_dano',
            id: 'otro-dano',
            titulo: 'Otro daño',
            corto: 'Otro daño',
            descripcion: 'Otra afectación.',
            opcionPrincipal: { clave: 'opcOtro', etiqueta: 'Otro' },
            grupos: []
        }
    ];

    type FormAsesor = {
        nombre: string;
        correo: string;
        telefono: string;
        sexo: '' | 'true' | 'false';
        status: '1' | '0';
        comentario: string;
    };

    type FormHistoAyuda = {
        delegacion: string;
        fecha: string;
        fud_id: string;
        tipo_ayuda: string;
        ambito: string;
        nombre: string;
        parentesco: string;
        costo: string;
        comentario: string;
        observaciones: string;
        folio: string;
        no_expediente_ts: string;
        nombre_iniciales: string;
        nombre_victima: string;
        sexo: string;
        edad: string;
        delito: string;
        municipio: string;
        tipo_victima: string;
        modalidad: string;
        psicologa: string;
    };

    type FormDesignacion = {
        fud_id: string;
        crear_expediente: '' | 'nuevo' | 'existente';
        numero_expediente: string;
        asesor_id: string;
        asunto: string;
        fecha: string;
        reg_oficialia: string;
        fecha_recepcion_saj: string;
        fecha_oficio: string;
        num_oficio_autoridad: string;
        num_oficio_saj: string;
        inst_dirige: string;
        cdi_nuat_cja_toca: string;
        municipio: string;
        victima: string;
        autoridad_respuesta: string;
        firmado_por: string;
        observacion: string;
    };

    const CAMPOS_DES_TEXTO: (keyof FormDesignacion)[] = [
        'reg_oficialia',
        'fecha_oficio',
        'num_oficio_autoridad',
        'num_oficio_saj',
        'inst_dirige',
        'cdi_nuat_cja_toca',
        'municipio',
        'victima',
        'autoridad_respuesta',
        'firmado_por',
        'observacion'
    ];

    // ------------------------------------------------------------------
    // Estado general
    // ------------------------------------------------------------------

    let pestanaActiva = $state<Pestana>('fuds');

    // Columnas visibles por tabla (persistentes por equipo)
    let columnasFuds = $state<Record<ClaveColumnaFuds, boolean>>(
        columnasTodasVisibles(CLAVES_COLUMNAS_FUDS)
    );
    let columnasDes = $state<Record<ClaveColumnaDes, boolean>>(
        columnasTodasVisibles(CLAVES_COLUMNAS_DES)
    );
    let columnasAses = $state<Record<ClaveColumnaAses, boolean>>(
        columnasTodasVisibles(CLAVES_COLUMNAS_ASES)
    );
    let columnasReg = $state<Record<ClaveColumnaReg, boolean>>(columnasRegPorDefecto());
    let menuColumnas = $state<Pestana | null>(null);
    let menuColumnasEl = $state<HTMLDivElement | undefined>(undefined);
    let menuColumnasRegEl = $state<HTMLDivElement | undefined>(undefined);

    // Filtros avanzados por pestaña (persistentes por equipo)
    let filtrosFuds = $state<FiltrosFuds>(filtrosFudsVacios());
    let filtrosDes = $state<FiltrosDes>(filtrosDesVacios());
    let filtrosAses = $state<FiltrosAses>(filtrosAsesVacios());
    let filtrosReg = $state<FiltrosReg>(filtrosRegVacios());
    let filtrosColumnasReg = $state<Record<string, string>>(filtrosColumnasRegVacios());
    let filtrosAbiertos = $state<Pestana | null>(null);

    // Estado de sincronización offline del módulo FUD
    let estadoFud = $state<EstadoFud | null>(null);
    let sincronizandoFud = $state(false);
    let estadoFudSolicitud = 0;

    // Pestaña FUDs
    let fuds = $state<FilaFud[]>([]);
    let fudTotal = $state(0);
    let fudPagina = $state(1);
    let fudBuscar = $state('');
    let fudCargando = $state(false);
    let fudError = $state('');
    let fudListo = $state(false);
    let fudIniciado = false;
    let fudSolicitud = 0;
    let fudAccionandoId = $state<number | null>(null);
    let imprimiendoFudId = $state<number | null>(null);
    let agregandoRegistroFudId = $state<number | null>(null);
    let duplicandoFudId = $state<number | null>(null);
    let temporizadorFuds: ReturnType<typeof setTimeout> | null = null;

    // Modal FUD
    let modalFud = $state(false);
    let editandoFudId = $state<number | null>(null);
    let formFud = $state<Record<CampoFud, string>>(vacioFormFud());
    let jsonForm = $state<Record<JsonCampo, string>>(vacioJsonForm());
    let guardandoFud = $state(false);
    let errorFormularioFud = $state('');
    let cargandoDetalleFud = $state(false);
    let errorCargaFud = $state('');
    let detalleFudSolicitud = 0;
    let archivoCurpInput = $state<HTMLInputElement>();
    let curpPdfCargando = $state(false);
    let curpPdfError = $state('');

    // Documentos del FUD
    let modalDocs = $state(false);
    let docsFud = $state<{ id: number; unico: string | null; folioFUD: string | null } | null>(
        null
    );
    let documentos = $state<DocumentoFud[]>([]);
    let docsCargando = $state(false);
    let docsError = $state('');
    let docForm = $state({ nombre_doc: '', comentario: '' });
    let docGuardando = $state(false);
    let docEliminando = $state<number | null>(null);
    let errorFormDoc = $state('');
    let errorAccionDoc = $state('');
    let arrastrandoDocs = $state(false);
    let docsSolicitud = 0;
    let archivosDoc = $state<ArchivoDoc[]>([]);
    let docProgreso = $state('');
    let vistaPrevia = $state<VistaPreviaDocumento | null>(null);
    let vistaPreviaCargando = $state<number | null>(null);

    // Pestaña Asesores
    let asesores = $state<Asesor[]>([]);
    let asesTotal = $state(0);
    let asesPagina = $state(1);
    let asesBuscar = $state('');
    let asesCargando = $state(false);
    let asesError = $state('');
    let asesListo = $state(false);
    let asesIniciado = false;
    let asesSolicitud = 0;
    let asesAccionandoId = $state<number | null>(null);
    let temporizadorAses: ReturnType<typeof setTimeout> | null = null;

    // Modal Asesor
    let modalAsesor = $state(false);
    let editandoAsesorId = $state<number | null>(null);
    let formAsesor = $state<FormAsesor>(vacioFormAsesor());
    let guardandoAsesor = $state(false);
    let errorFormAsesor = $state('');

    // Pestaña Historial De Ayudas
    let histoAyudas = $state<HistoAyuda[]>([]);
    let histTotal = $state(0);
    let histPagina = $state(1);
    let histBuscar = $state('');
    let histCargando = $state(false);
    let histError = $state('');
    let histListo = $state(false);
    let histIniciado = false;
    let histSolicitud = 0;
    let histAccionandoId = $state<number | null>(null);
    let generandoReciboHistId = $state<number | null>(null);
    let temporizadorHist: ReturnType<typeof setTimeout> | null = null;

    // Modal Historial De Ayudas
    let modalHist = $state(false);
    let editandoHistId = $state<number | null>(null);
    let formHist = $state<FormHistoAyuda>(vacioFormHist());
    let guardandoHist = $state(false);
    let errorFormHist = $state('');
    let opcionesHist = $state<OpcionesHist>({ delegaciones: [], ayudas: [] });
    let opcionesHistCargando = $state(false);
    let histFudBuscar = $state('');
    let histFudResultados = $state<FudOpcionHist[]>([]);
    let histFudBuscando = $state(false);
    let temporizadorFudHist: ReturnType<typeof setTimeout> | null = null;

    // Pestaña Designaciones
    let designaciones = $state<FilaDesignacion[]>([]);
    let desTotal = $state(0);
    let desPagina = $state(1);
    let desBuscar = $state('');
    let desFiltroFudId = $state('');
    let desCargando = $state(false);
    let exportandoDes = $state(false);
    let desError = $state('');
    let desListo = $state(false);
    let desIniciado = false;
    let desSolicitud = 0;
    let desAccionandoId = $state<number | null>(null);
    let generandoWordDesId = $state<number | null>(null);
    let abriendoRegistroOficialiaId = $state<number | null>(null);
    let temporizadorDes: ReturnType<typeof setTimeout> | null = null;

    // Select de asesores para designaciones
    let asesoresActivos = $state<Asesor[]>([]);
    let asesoresActivosCargando = $state(false);
    let asesoresActivosError = $state('');

    // Modal Designación
    let modalDes = $state(false);
    let editandoDesId = $state<number | null>(null);
    let formDes = $state<FormDesignacion>(vacioFormDesignacion());
    let guardandoDes = $state(false);
    let errorFormDes = $state('');
    let cargandoDetalleDes = $state(false);
    let errorCargaDes = $state('');
    let detalleDesSolicitud = 0;
    let detalleAsesorRaw = $state<string | number | null>(null);
    let asesorNombreEdicion = $state('');

    // Pestaña Registro
    let registros = $state<FilaRegistro[]>([]);
    let regTotal = $state(0);
    let regPagina = $state(1);
    let regCargando = $state(false);
    let exportandoReg = $state(false);
    let regError = $state('');
    let regListo = $state(false);
    let regIniciado = false;
    let regSolicitud = 0;
    let regAccionandoId = $state<number | null>(null);
    let temporizadorReg: ReturnType<typeof setTimeout> | null = null;
    let generandoFormatoReg = $state<string | null>(null);
    let documentosRegistro = $state<DocumentoFud[]>([]);
    let documentosRegistroCargando = $state(false);
    let documentosRegistroError = $state('');
    let documentosRegistroSolicitud = 0;

    // Modal Registro
    let modalReg = $state(false);
    let editandoRegId = $state<number | null>(null);
    let formReg = $state<Record<CampoRegistro, string>>(vacioFormRegistro());
    let seccionReg = $state<SeccionRegId>('solicitante');
    let guardandoReg = $state(false);
    let errorFormularioReg = $state('');
    let cargandoDetalleReg = $state(false);
    let errorCargaReg = $state('');
    let detalleRegSolicitud = 0;
    let seguimientosReg = $state<SeguimientoReg[]>([]);
    let resumenReg = $state<{
        anio: number;
        mes: number;
        elementos: { clave: string; titulo: string; valor: number; meta: number }[];
    } | null>(null);
    let resumenRegCargando = $state(false);
    let resumenRegError = $state('');
    let resumenRegSolicitud = 0;
    let generandoReg = $state(false);
    const registroYaGenerado = $derived(
        Boolean(
            formReg.memodireccion.trim() ||
                formReg.oficio_reg.trim() ||
                formReg.REGISTRO.trim()
        )
    );

    // ------------------------------------------------------------------
    // Derivados
    // ------------------------------------------------------------------

    const perfilRegistro = $derived(
        app.esAdministrador() ||
            (app.usuario?.roles.some((rol) => rol.trim().toUpperCase() === 'REGISTRO') ?? false)
    );
    const pestanasPermitidas = $derived.by((): Pestana[] => {
        if (app.esAdministrador()) {
            return ['fuds', 'designaciones', 'asesores', 'registro', 'historial'];
        }
        const roles = (app.usuario?.roles ?? []).map((rol) => rol.trim().toUpperCase());
        const esRolFuds = roles.includes('FUDS');
        const esRolRegistro = roles.includes('REGISTRO');
        const esRolDaj = roles.includes('DAJ');
        const esRolAyudas = roles.includes('AYUDAS');
        const permitidas: Pestana[] = [];
        if (esRolFuds && app.permiso('fud:leer')) permitidas.push('fuds');
        if (esRolDaj) {
            if (app.permiso('designaciones:leer')) permitidas.push('designaciones');
            if (app.permiso('asesores:leer')) permitidas.push('asesores');
        }
        if (esRolRegistro && app.permiso('registros:leer')) permitidas.push('registro');
        if (esRolAyudas && app.permiso('fud:leer')) permitidas.push('historial');
        if (!esRolFuds && !esRolRegistro && !esRolDaj && !esRolAyudas) {
            // Roles personalizados con permisos explícitos del módulo.
            if (app.permiso('fud:leer')) permitidas.push('fuds', 'historial');
            if (app.permiso('designaciones:leer')) permitidas.push('designaciones');
            if (app.permiso('asesores:leer')) permitidas.push('asesores');
            if (perfilRegistro && app.permiso('registros:leer')) permitidas.push('registro');
        }
        return [...new Set(permitidas)];
    });

    const pestanaVisible: Pestana = $derived.by(() => {
        if (pestanasPermitidas.includes(pestanaActiva)) return pestanaActiva;
        return pestanasPermitidas[0] ?? 'fuds';
    });

    const fudPaginas = $derived(totalPaginas(fudTotal, TAMANO));
    const desPaginas = $derived(totalPaginas(desTotal, TAMANO));
    const asesPaginas = $derived(totalPaginas(asesTotal, TAMANO));
    const regPaginas = $derived(totalPaginas(regTotal, TAMANO));
    const histPaginas = $derived(totalPaginas(histTotal, TAMANO));
    const histTiposAyuda = $derived(
        [
            ...new Set([
                ...opcionesHist.ayudas.map((ayuda) => ayuda.tipo).filter(Boolean),
                ...(formHist.tipo_ayuda ? [formHist.tipo_ayuda] : [])
            ])
        ]
    );
    const histAmbitosAyuda = $derived(
        [
            ...new Set([
                ...opcionesHist.ayudas
                    .filter((ayuda) => ayuda.tipo === formHist.tipo_ayuda)
                    .map((ayuda) => ayuda.nombre)
                    .filter(Boolean),
                ...(formHist.ambito ? [formHist.ambito] : [])
            ])
        ]
    );
    const docsConArchivo = $derived(
        documentos.filter((documento) => documento.tiene_archivo === true).length
    );
    const docTotalBytes = $derived(archivosDoc.reduce((suma, item) => suma + item.tamano, 0));
    const docProgresoPct = $derived.by(() => {
        const [hecho, total] = docProgreso.split('/').map(Number);
        if (!hecho || !total || !Number.isFinite(total)) return 0;
        return Math.min(100, Math.round((hecho / total) * 100));
    });

    const columnasFudsVisibles = $derived(
        COLUMNAS_FUDS.filter((columna) => columnasFuds[columna.clave]).length
    );
    const columnasDesVisibles = $derived(
        COLUMNAS_DES.filter((columna) => columnasDes[columna.clave]).length
    );
    const columnasAsesVisibles = $derived(
        COLUMNAS_ASES.filter((columna) => columnasAses[columna.clave]).length
    );
    const columnasRegVisibles = $derived(
        COLUMNAS_REG.filter((columna) => columnasReg[columna.clave]).length
    );

    const resumenFiltrosFuds: string[] = $derived.by(() => {
        const filtros = normalizarFiltrosFuds(filtrosFuds);
        const lista: string[] = [];
        if (filtros.year) lista.push(`Año: ${filtros.year}`);
        if (filtros.edad_min && filtros.edad_max) {
            lista.push(`Edad: ${filtros.edad_min}–${filtros.edad_max}`);
        } else if (filtros.edad_min) {
            lista.push(`Edad: ≥${filtros.edad_min}`);
        } else if (filtros.edad_max) {
            lista.push(`Edad: ≤${filtros.edad_max}`);
        }
        if (filtros.sexo_victima) lista.push(`Sexo de la víctima: ${filtros.sexo_victima}`);
        if (filtros.tipovictima) {
            const etiquetas: Record<string, string> = {
                '1': 'Víctima directa',
                '2': 'Víctima indirecta',
                '3': 'Víctima potencial'
            };
            lista.push(`Tipo de víctima: ${etiquetas[filtros.tipovictima] ?? filtros.tipovictima}`);
        }
        if (filtros.municipio_hechos) {
            lista.push(`Municipio de hechos: ${filtros.municipio_hechos}`);
        }
        if (filtros.delito) lista.push(`Delito: ${filtros.delito}`);
        if (filtros.asesor) lista.push(`Asesor actual: ${filtros.asesor}`);
        if (filtros.fecha_desde) lista.push(`Desde: ${filtros.fecha_desde}`);
        if (filtros.fecha_hasta) lista.push(`Hasta: ${filtros.fecha_hasta}`);
        if (filtros.con_documentos === 'true') lista.push('Con documentos: Sí');
        if (filtros.con_documentos === 'false') lista.push('Con documentos: No');
        if (filtros.con_asesor === 'true') lista.push('Con asesor: Sí');
        if (filtros.con_asesor === 'false') lista.push('Con asesor: No');
        return lista;
    });
    const filtrosFudsActivos = $derived(resumenFiltrosFuds.length);

    const resumenFiltrosDes: string[] = $derived.by(() => {
        const filtros = normalizarFiltrosDes(filtrosDes);
        const lista: string[] = [];
        if (filtros.status === 'true') lista.push('Estatus: Activas');
        if (filtros.status === 'false') lista.push('Estatus: Inactivas');
        if (filtros.asunto) lista.push(`Asunto: ${filtros.asunto}`);
        if (filtros.asesor) lista.push(`Asesor: ${filtros.asesor}`);
        if (filtros.fecha_desde) lista.push(`Desde: ${filtros.fecha_desde}`);
        if (filtros.fecha_hasta) lista.push(`Hasta: ${filtros.fecha_hasta}`);
        if (filtros.enviado === 'true') lista.push('Enviado: Sí');
        if (filtros.enviado === 'false') lista.push('Enviado: No');
        return lista;
    });
    const filtrosDesActivos = $derived(resumenFiltrosDes.length);

    const resumenFiltrosAses: string[] = $derived.by(() => {
        const filtros = normalizarFiltrosAses(filtrosAses);
        const lista: string[] = [];
        if (filtros.status === 'true') lista.push('Estatus: Activos');
        if (filtros.status === 'false') lista.push('Estatus: Inactivos');
        if (filtros.sexo) {
            const etiquetas: Record<string, string> = {
                hombre: 'Hombre',
                mujer: 'Mujer',
                sin_definir: 'Sin definir'
            };
            lista.push(`Sexo: ${etiquetas[filtros.sexo] ?? filtros.sexo}`);
        }
        if (filtros.con_designaciones === 'true') {
            lista.push('Con designaciones activas: Sí');
        }
        if (filtros.con_designaciones === 'false') {
            lista.push('Con designaciones activas: No');
        }
        return lista;
    });
    const filtrosAsesActivos = $derived(resumenFiltrosAses.length);

    const resumenFiltrosRegAvanzados: string[] = $derived.by(() => {
        const filtros = normalizarFiltrosReg(filtrosReg);
        const lista: string[] = [];
        if (filtros.con_registro === 'true') lista.push('Con registro');
        if (filtros.con_registro === 'false') lista.push('Sin registro');
        if (filtros.info_gob) lista.push(`INFO_GOB: ${filtros.info_gob}`);
        if (filtros.controlr) lista.push(`CONTROLR: ${filtros.controlr}`);
        if (filtros.municipio) lista.push(`Municipio: ${filtros.municipio}`);
        if (filtros.numeroexpediente_desde && filtros.numeroexpediente_hasta) {
            lista.push(
                `No. expediente: ${filtros.numeroexpediente_desde}–${filtros.numeroexpediente_hasta}`
            );
        } else if (filtros.numeroexpediente_desde) {
            lista.push(`No. expediente desde: ${filtros.numeroexpediente_desde}`);
        } else if (filtros.numeroexpediente_hasta) {
            lista.push(`No. expediente hasta: ${filtros.numeroexpediente_hasta}`);
        }
        if (filtros.anio_expediente) {
            lista.push(`Año de expediente: ${filtros.anio_expediente}`);
        }
        if (filtros.tipodevictima) {
            const etiquetas: Record<string, string> = {
                '1': 'Víctima Directa',
                '2': 'Víctima Indirecta',
                '3': 'Víctima Potencial'
            };
            lista.push(
                `Tipo de víctima: ${etiquetas[filtros.tipodevictima] ?? filtros.tipodevictima}`
            );
        }
        if (filtros.sexo) lista.push(`Sexo: ${filtros.sexo}`);
        return lista;
    });
    const resumenFiltrosRegColumnas: string[] = $derived.by(() =>
        COLUMNAS_REG.flatMap((columna) => {
            const valor = (filtrosColumnasReg[columna.clave] ?? '').trim();
            return valor ? [`${columna.etiqueta}: ${valor}`] : [];
        })
    );
    const resumenFiltrosReg = $derived([
        ...resumenFiltrosRegAvanzados,
        ...resumenFiltrosRegColumnas
    ]);
    const filtrosRegActivos = $derived(resumenFiltrosReg.length);
    const filtrosRegAvanzadosActivos = $derived(resumenFiltrosRegAvanzados.length);

    const seccionesRegVisibles: { id: SeccionRegId; titulo: string; corto: string }[] =
        $derived.by(() => {
            const lista: { id: SeccionRegId; titulo: string; corto: string }[] =
                SECCIONES_REGISTRO.map((seccion) => ({
                    id: seccion.id,
                    titulo: seccion.titulo,
                    corto: seccion.corto
                }));
            if (editandoRegId !== null) {
                lista.push(
                    { id: 'seguimiento', titulo: 'Seguimiento', corto: 'Seguimiento' },
                    { id: 'formatos', titulo: 'Formatos', corto: 'Formatos' },
                    { id: 'documentos', titulo: 'Documentos', corto: 'Documentos' }
                );
            }
            return lista;
        });

    const seccionRegDatosActual: SeccionRegistro | null = $derived(
        SECCIONES_REGISTRO.find((seccion) => seccion.id === seccionReg) ?? null
    );

    const jsonInvalidos: { clave: JsonCampo; etiqueta: string; error: string }[] = $derived.by(
        () => {
            const lista: { clave: JsonCampo; etiqueta: string; error: string }[] = [];
            for (const campo of CAMPOS_JSON) {
                const texto = jsonForm[campo.clave].trim();
                if (!texto) continue;
                const resultado = parsearJsonCampo(texto);
                if (!resultado.ok) {
                    lista.push({
                        clave: campo.clave,
                        etiqueta: campo.etiqueta,
                        error: resultado.error
                    });
                }
            }
            return lista;
        }
    );

    const estadoFudVista: VistaEstadoFud | null = $derived.by(() => {
        const estado = estadoFud;
        if (!estado) return null;
        const pendientes = estado.pendientes;
        const conflictos = estado.conflictos;
        const error = estado.ultimo_error?.trim() ?? '';
        if (estado.fuera_de_linea) {
            const extraPendientes =
                pendientes > 0 ? ` ${pendientes} operación(es) pendiente(s) de sincronizar.` : '';
            return {
                clave: 'sin-conexion',
                etiqueta: 'Sin conexión',
                clases: 'bg-amber-100 text-amber-800',
                descripcion: `Se muestran datos guardados localmente; las altas, ediciones y eliminaciones se encolan y se enviarán al recuperar la conexión.${extraPendientes}`
            };
        }
        if (!estado.configurada) {
            return {
                clave: 'sin-configurar',
                etiqueta: 'Sin configurar',
                clases: 'bg-slate-200 text-slate-700',
                descripcion: 'Configure la Base FUD en Configuración para consultar y sincronizar datos.'
            };
        }
        if (conflictos > 0) {
            return {
                clave: 'conflicto',
                etiqueta: 'Conflicto de sincronización',
                clases: 'bg-rose-100 text-rose-800',
                descripcion: `Hay ${conflictos} operación(es) con conflicto; no se sobrescriben automáticamente.`
            };
        }
        if (error) {
            return {
                clave: 'error',
                etiqueta: 'Error de sincronización',
                clases: 'bg-rose-100 text-rose-800',
                descripcion: 'La última sincronización reportó un error.'
            };
        }
        if (pendientes > 0) {
            return {
                clave: 'pendiente',
                etiqueta: `Pendiente de sincronizar (${pendientes})`,
                clases: 'bg-amber-100 text-amber-800',
                descripcion: `${pendientes} operación(es) guardada(s) localmente esperan sincronizarse con la Base FUD.`
            };
        }
        return {
            clave: 'en-linea',
            etiqueta: 'En línea',
            clases: 'bg-emerald-100 text-emerald-800',
            descripcion: ''
        };
    });

    const baseFudEnLinea = $derived(
        !!estadoFud && estadoFud.configurada && !estadoFud.fuera_de_linea
    );
    const estadoBaseFudTexto = $derived(
        baseFudEnLinea ? 'Base FUD en línea' : 'Base FUD desconectada'
    );
    const mostrarEstadoFud = $derived(
        !!estadoFud && !!estadoFudVista && estadoFudVista.clave !== 'en-linea'
    );
    const mostrarBotonSincronizar = $derived(
        !!estadoFud &&
            (estadoFud.pendientes > 0 || estadoFud.conflictos > 0 || estadoFud.fuera_de_linea)
    );

    const opcionesAsesor: { valor: string; etiqueta: string }[] = $derived.by(() => {
        const opciones = asesoresActivos
            .map((asesor) => ({
                valor: String(asesor.tempid ?? ''),
                etiqueta: asesor.nombre ?? `Asesor ${asesor.tempid ?? asesor.id}`
            }))
            .filter((opcion) => opcion.valor !== '');
        const actual = formDes.asesor_id;
        if (actual && !opciones.some((opcion) => opcion.valor === actual)) {
            opciones.unshift({
                valor: actual,
                etiqueta: asesorNombreEdicion || `Asesor ${actual}`
            });
        }
        return opciones;
    });

    // ------------------------------------------------------------------
    // Ciclo de vida
    // ------------------------------------------------------------------

    onMount(() => {
        cargarColumnasGuardadas();
        cargarFiltrosGuardados();
        void cargarEstadoFud();
        if (pestanasPermitidas.length === 0) return;
        const inicial = pestanaVisible;
        pestanaActiva = inicial;
        if (inicial === 'fuds') {
            fudIniciado = true;
            void cargarFuds(false);
        } else if (inicial === 'designaciones') {
            desIniciado = true;
            void cargarDesignaciones();
        } else if (inicial === 'asesores') {
            asesIniciado = true;
            void cargarAsesores();
        } else if (inicial === 'registro') {
            regIniciado = true;
            void cargarRegistros();
        } else if (inicial === 'historial') {
            histIniciado = true;
            void cargarHistorial();
        }
    });

    onDestroy(() => {
        if (temporizadorFuds) clearTimeout(temporizadorFuds);
        if (temporizadorDes) clearTimeout(temporizadorDes);
        if (temporizadorAses) clearTimeout(temporizadorAses);
        if (temporizadorReg) clearTimeout(temporizadorReg);
        if (temporizadorHist) clearTimeout(temporizadorHist);
        if (temporizadorFudHist) clearTimeout(temporizadorFudHist);
        liberarVistaPrevia();
    });

    // ------------------------------------------------------------------
    // Sincronización offline del módulo FUD
    // ------------------------------------------------------------------

    function normalizarEstadoFud(crudo: Partial<EstadoFud> | null | undefined): EstadoFud {
        const error = crudo?.ultimo_error ? String(crudo.ultimo_error).trim() : '';
        const ultimaSync = crudo?.ultima_sync ? String(crudo.ultima_sync).trim() : '';
        return {
            configurada: Boolean(crudo?.configurada),
            fuera_de_linea: Boolean(crudo?.fuera_de_linea),
            pendientes: Math.max(0, Number(crudo?.pendientes) || 0),
            conflictos: Math.max(0, Number(crudo?.conflictos) || 0),
            ultimo_error: error || null,
            ultima_sync: ultimaSync || null
        };
    }

    async function cargarEstadoFud(): Promise<EstadoFud | null> {
        const solicitud = ++estadoFudSolicitud;
        try {
            const respuesta = await api<Partial<EstadoFud>>('GET', '/api/v1/fud/sincronizacion');
            if (solicitud !== estadoFudSolicitud) return estadoFud;
            estadoFud = normalizarEstadoFud(respuesta);
        } catch {
            // El indicador conserva el último estado conocido; las operaciones
            // reportan su propio error mediante app.avisar.
        }
        return estadoFud;
    }

    function avisarResultadoFud(mensaje: string, estado: EstadoFud | null = estadoFud) {
        if (estado && (estado.pendientes > 0 || estado.fuera_de_linea)) {
            app.avisar('Guardado localmente; pendiente de sincronizar');
        } else {
            app.avisar(mensaje);
        }
    }

    async function recargarPestanaActiva(recargarEstado = true) {
        if (pestanaVisible === 'designaciones') {
            await cargarDesignaciones(recargarEstado);
        } else if (pestanaVisible === 'asesores') {
            await cargarAsesores(recargarEstado);
        } else if (pestanaVisible === 'registro') {
            await cargarRegistros(recargarEstado);
        } else {
            await cargarFuds(recargarEstado);
        }
    }

    async function sincronizarFud() {
        if (sincronizandoFud) return;
        sincronizandoFud = true;
        try {
            const respuesta = await api<Partial<ResultadoSyncFud>>(
                'POST',
                '/api/v1/fud/sincronizar'
            );
            const estado = normalizarEstadoFud(respuesta);
            estadoFud = estado;
            const sincronizados = Math.max(0, Number(respuesta?.sincronizados) || 0);
            if (estado.conflictos > 0 || estado.ultimo_error) {
                const detalle = estado.ultimo_error ? `: ${estado.ultimo_error}` : '';
                app.avisar(
                    estado.conflictos > 0
                        ? `Sincronización con ${estado.conflictos} conflicto(s)${detalle}`
                        : `Error de sincronización${detalle}`,
                    'error'
                );
            } else if (estado.fuera_de_linea) {
                app.avisar('Sin conexión con la Base FUD; los cambios siguen pendientes', 'error');
            } else if (sincronizados > 0) {
                app.avisar(`Sincronización completada: ${sincronizados} operación(es)`);
            } else {
                app.avisar('Sincronización completada');
            }
            await recargarPestanaActiva(false);
        } catch (error) {
            app.avisar(String(error), 'error');
            await cargarEstadoFud();
        } finally {
            sincronizandoFud = false;
        }
    }

    // ------------------------------------------------------------------
    // Utilidades de formato y normalización
    // ------------------------------------------------------------------

    function fechaHoy(): string {
        const hoy = new Date();
        return `${hoy.getFullYear()}-${String(hoy.getMonth() + 1).padStart(2, '0')}-${String(
            hoy.getDate()
        ).padStart(2, '0')}`;
    }

    function textoValor(valor: unknown): string {
        if (valor === null || valor === undefined) return '';
        if (typeof valor === 'string') return valor;
        if (typeof valor === 'number' || typeof valor === 'boolean') return String(valor);
        return JSON.stringify(valor);
    }

    function valorFecha(valor: unknown): string {
        const texto = textoValor(valor).trim();
        if (!texto) return '';
        const coincidencia = /^(\d{4}-\d{2}-\d{2})/.exec(texto);
        return coincidencia ? coincidencia[1] : '';
    }

    function textoJsonDetalle(valor: unknown): string {
        if (valor === null || valor === undefined) return '';
        if (typeof valor === 'string') {
            const texto = valor.trim();
            if (!texto) return '';
            try {
                const analizado: unknown = JSON.parse(texto);
                return JSON.stringify(analizado, null, 2);
            } catch {
                return texto;
            }
        }
        return JSON.stringify(valor, null, 2);
    }

    function formatearFechaCorta(valor: string | null | undefined): string {
        if (!valor) return '—';
        const texto = String(valor).trim();
        if (!texto) return '—';
        const soloFecha = /^(\d{4})-(\d{2})-(\d{2})/.exec(texto);
        if (soloFecha) {
            const fecha = new Date(
                Number(soloFecha[1]),
                Number(soloFecha[2]) - 1,
                Number(soloFecha[3])
            );
            if (!Number.isNaN(fecha.getTime())) {
                return fecha.toLocaleDateString('es-MX', {
                    day: '2-digit',
                    month: 'short',
                    year: 'numeric'
                });
            }
        }
        const fecha = new Date(texto);
        if (Number.isNaN(fecha.getTime())) return texto;
        return fecha.toLocaleDateString('es-MX', {
            day: '2-digit',
            month: 'short',
            year: 'numeric'
        });
    }

    function formatearEdadFud(valor: string | number | null | undefined): string {
        if (valor === null || valor === undefined) return '—';
        const texto = String(valor).trim();
        if (!texto) return '—';
        return `${texto} años`;
    }

    function formatearFechaHora(valor: string | null | undefined): string {
        if (!valor) return '—';
        const fecha = new Date(valor);
        if (Number.isNaN(fecha.getTime())) return String(valor);
        return fecha.toLocaleString('es-MX', {
            day: '2-digit',
            month: 'short',
            year: 'numeric',
            hour: '2-digit',
            minute: '2-digit'
        });
    }

    function esInactivo(valor: unknown): boolean {
        return valor === false || valor === 0 || valor === '0' || valor === 'false';
    }

    function esAsesorActivo(valor: unknown): boolean {
        return valor === true || valor === 1 || valor === '1' || valor === 'true';
    }

    function etiquetaSexo(valor: unknown): string {
        if (valor === true || valor === 1 || valor === 'true') return 'Hombre';
        if (valor === false || valor === 0 || valor === 'false') return 'Mujer';
        return 'Sin definir';
    }

    function claseAsunto(asunto: string | null): string {
        if (asunto === 'AA') return 'bg-sky-100 text-sky-700';
        if (asunto === 'RA') return 'bg-violet-100 text-violet-700';
        return 'bg-slate-100 text-slate-600';
    }

    function irASeccion(id: string) {
        const elemento = document.getElementById(id);
        if (!elemento) return;
        const reducir = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
        elemento.scrollIntoView({ behavior: reducir ? 'auto' : 'smooth', block: 'start' });
    }

    // ------------------------------------------------------------------
    // Formularios vacíos
    // ------------------------------------------------------------------

    function vacioFormFud(): Record<CampoFud, string> {
        return Object.fromEntries(CAMPOS_TEXTO.map((clave) => [clave, ''])) as Record<
            CampoFud,
            string
        >;
    }

    function vacioJsonForm(): Record<JsonCampo, string> {
        return Object.fromEntries(CAMPOS_JSON.map((campo) => [campo.clave, ''])) as Record<
            JsonCampo,
            string
        >;
    }

    function vacioFormAsesor(): FormAsesor {
        return { nombre: '', correo: '', telefono: '', sexo: '', status: '1', comentario: '' };
    }

    const DELEGACIONES_HIST = ['CA PUE', 'CA TEZ', 'CA HUA', 'CA IZM'];

    function fechaHoyLocalHist(): string {
        const hoy = new Date();
        const mes = String(hoy.getMonth() + 1).padStart(2, '0');
        const dia = String(hoy.getDate()).padStart(2, '0');
        return `${hoy.getFullYear()}-${mes}-${dia}`;
    }

    function vacioFormHist(): FormHistoAyuda {
        return {
            delegacion: '',
            fecha: fechaHoyLocalHist(),
            fud_id: '',
            tipo_ayuda: '',
            ambito: '',
            nombre: '',
            parentesco: '',
            costo: '',
            comentario: '',
            observaciones: '',
            folio: '',
            no_expediente_ts: '',
            nombre_iniciales: '',
            nombre_victima: '',
            sexo: '',
            edad: '',
            delito: '',
            municipio: '',
            tipo_victima: '',
            modalidad: '',
            psicologa: ''
        };
    }

    function vacioFormDesignacion(): FormDesignacion {
        return {
            fud_id: '',
            crear_expediente: '',
            numero_expediente: '',
            asesor_id: '',
            asunto: '',
            fecha: '',
            reg_oficialia: '',
            fecha_recepcion_saj: '',
            fecha_oficio: '',
            num_oficio_autoridad: '',
            num_oficio_saj: '',
            inst_dirige: '',
            cdi_nuat_cja_toca: '',
            municipio: '',
            victima: '',
            autoridad_respuesta: '',
            firmado_por: '',
            observacion: ''
        };
    }

    // ------------------------------------------------------------------
    // Columnas configurables por tabla
    // ------------------------------------------------------------------

    function columnasTodasVisibles<T extends string>(claves: readonly T[]): Record<T, boolean> {
        const resultado = {} as Record<T, boolean>;
        for (const clave of claves) resultado[clave] = true;
        return resultado;
    }

    function columnasRegPorDefecto(): Record<ClaveColumnaReg, boolean> {
        const resultado = columnasTodasVisibles(CLAVES_COLUMNAS_REG);
        for (const clave of CLAVES_COLUMNAS_REG_OCULTAS) resultado[clave] = false;
        return resultado;
    }

    function leerColumnasGuardadas<T extends string>(
        llave: string,
        claves: readonly T[],
        porDefecto?: Record<T, boolean>
    ): Record<T, boolean> {
        const base = porDefecto ? { ...porDefecto } : columnasTodasVisibles(claves);
        const resultado = { ...base };
        try {
            const guardado = window.localStorage.getItem(llave);
            if (!guardado) return resultado;
            const valores: unknown = JSON.parse(guardado);
            if (!valores || typeof valores !== 'object') return resultado;
            for (const clave of claves) {
                const valor = (valores as Record<string, unknown>)[clave];
                if (typeof valor === 'boolean') resultado[clave] = valor;
            }
            if (!claves.some((clave) => resultado[clave])) return { ...base };
        } catch {
            return { ...base };
        }
        return resultado;
    }

    function guardarColumnas(llave: string, valor: Record<string, boolean>) {
        try {
            window.localStorage.setItem(llave, JSON.stringify(valor));
        } catch {
            // Si el almacenamiento local no está disponible se conserva en memoria.
        }
    }

    function cargarColumnasGuardadas() {
        columnasFuds = leerColumnasGuardadas(CLAVE_COLUMNAS_FUDS, CLAVES_COLUMNAS_FUDS);
        columnasDes = leerColumnasGuardadas(CLAVE_COLUMNAS_DES, CLAVES_COLUMNAS_DES);
        columnasAses = leerColumnasGuardadas(CLAVE_COLUMNAS_ASES, CLAVES_COLUMNAS_ASES);
        columnasReg = leerColumnasGuardadas(
            CLAVE_COLUMNAS_REG,
            CLAVES_COLUMNAS_REG,
            columnasRegPorDefecto()
        );
    }

    function alternarColumnaFuds(clave: ClaveColumnaFuds, visible: boolean) {
        if (!visible && columnasFudsVisibles === 1) return;
        columnasFuds = { ...columnasFuds, [clave]: visible };
        guardarColumnas(CLAVE_COLUMNAS_FUDS, columnasFuds);
    }

    function mostrarTodasColumnasFuds() {
        columnasFuds = columnasTodasVisibles(CLAVES_COLUMNAS_FUDS);
        guardarColumnas(CLAVE_COLUMNAS_FUDS, columnasFuds);
    }

    function alternarColumnaDes(clave: ClaveColumnaDes, visible: boolean) {
        if (!visible && columnasDesVisibles === 1) return;
        columnasDes = { ...columnasDes, [clave]: visible };
        guardarColumnas(CLAVE_COLUMNAS_DES, columnasDes);
    }

    function mostrarTodasColumnasDes() {
        columnasDes = columnasTodasVisibles(CLAVES_COLUMNAS_DES);
        guardarColumnas(CLAVE_COLUMNAS_DES, columnasDes);
    }

    function alternarColumnaAses(clave: ClaveColumnaAses, visible: boolean) {
        if (!visible && columnasAsesVisibles === 1) return;
        columnasAses = { ...columnasAses, [clave]: visible };
        guardarColumnas(CLAVE_COLUMNAS_ASES, columnasAses);
    }

    function mostrarTodasColumnasAses() {
        columnasAses = columnasTodasVisibles(CLAVES_COLUMNAS_ASES);
        guardarColumnas(CLAVE_COLUMNAS_ASES, columnasAses);
    }

    function alternarColumnaReg(clave: ClaveColumnaReg, visible: boolean) {
        if (!visible && columnasRegVisibles === 1) return;
        columnasReg = { ...columnasReg, [clave]: visible };
        guardarColumnas(CLAVE_COLUMNAS_REG, columnasReg);
    }

    function mostrarTodasColumnasReg() {
        columnasReg = columnasTodasVisibles(CLAVES_COLUMNAS_REG);
        guardarColumnas(CLAVE_COLUMNAS_REG, columnasReg);
    }

    function alternarMenuColumnas(pestana: Pestana) {
        menuColumnas = menuColumnas === pestana ? null : pestana;
        if (menuColumnas) filtrosAbiertos = null;
    }

    function cerrarMenuColumnas(evento: MouseEvent) {
        if (!menuColumnas) return;
        const destino = evento.target as Node | null;
        if (
            destino &&
            (menuColumnasEl?.contains(destino) || menuColumnasRegEl?.contains(destino))
        ) {
            return;
        }
        menuColumnas = null;
    }

    function alPresionarTecla(evento: KeyboardEvent) {
        if (evento.key !== 'Escape') return;
        if (menuColumnas) menuColumnas = null;
        if (filtrosAbiertos) filtrosAbiertos = null;
    }

    // ------------------------------------------------------------------
    // Filtros avanzados por pestaña
    // ------------------------------------------------------------------

    function filtrosFudsVacios(): FiltrosFuds {
        return {
            year: '',
            edad_min: '',
            edad_max: '',
            sexo_victima: '',
            tipovictima: '',
            municipio_hechos: '',
            delito: '',
            asesor: '',
            fecha_desde: '',
            fecha_hasta: '',
            con_documentos: '',
            con_asesor: ''
        };
    }

    function filtrosDesVacios(): FiltrosDes {
        return {
            status: '',
            asunto: '',
            asesor: '',
            fecha_desde: '',
            fecha_hasta: '',
            enviado: ''
        };
    }

    function filtrosAsesVacios(): FiltrosAses {
        return { status: '', sexo: '', con_designaciones: '' };
    }

    function filtrosRegVacios(): FiltrosReg {
        return {
            buscar: '',
            con_registro: '',
            info_gob: '',
            controlr: '',
            municipio: '',
            numeroexpediente_desde: '',
            numeroexpediente_hasta: '',
            anio_expediente: '',
            tipodevictima: '',
            sexo: ''
        };
    }

    function filtrosColumnasRegVacios(): Record<string, string> {
        const resultado: Record<string, string> = {};
        for (const clave of CLAVES_COLUMNAS_REG) resultado[clave] = '';
        return resultado;
    }

    function fechaFiltroValida(valor: string): boolean {
        return /^\d{4}-\d{2}-\d{2}$/.test(valor);
    }

    function booleanoFiltro(valor: string): string {
        return valor === 'true' || valor === 'false' ? valor : '';
    }

    function normalizarEdadFiltro(valor: string | null | undefined): string {
        const texto = (valor ?? '').trim();
        if (!/^\d+$/.test(texto)) return '';
        const numero = Number(texto);
        return Number.isInteger(numero) && numero >= 0 && numero <= 150 ? String(numero) : '';
    }

    function normalizarFiltrosFuds(filtros: FiltrosFuds): FiltrosFuds {
        const year = filtros.year.trim();
        const anio =
            /^\d{4}$/.test(year) && Number(year) >= 2000 && Number(year) <= 2099 ? year : '';
        const sexoVictima =
            filtros.sexo_victima === 'Hombre' || filtros.sexo_victima === 'Mujer'
                ? filtros.sexo_victima
                : '';
        const tipoVictima = ['1', '2', '3'].includes(filtros.tipovictima)
            ? filtros.tipovictima
            : '';
        const fechaDesde = filtros.fecha_desde.trim();
        const fechaHasta = filtros.fecha_hasta.trim();
        return {
            year: anio,
            edad_min: normalizarEdadFiltro(filtros.edad_min),
            edad_max: normalizarEdadFiltro(filtros.edad_max),
            sexo_victima: sexoVictima,
            tipovictima: tipoVictima,
            municipio_hechos: filtros.municipio_hechos.trim(),
            delito: filtros.delito.trim(),
            asesor: filtros.asesor.trim(),
            fecha_desde: fechaFiltroValida(fechaDesde) ? fechaDesde : '',
            fecha_hasta: fechaFiltroValida(fechaHasta) ? fechaHasta : '',
            con_documentos: booleanoFiltro(filtros.con_documentos),
            con_asesor: booleanoFiltro(filtros.con_asesor)
        };
    }

    function normalizarFiltrosDes(filtros: FiltrosDes): FiltrosDes {
        const fechaDesde = filtros.fecha_desde.trim();
        const fechaHasta = filtros.fecha_hasta.trim();
        return {
            status: booleanoFiltro(filtros.status),
            asunto: filtros.asunto === 'AA' || filtros.asunto === 'RA' ? filtros.asunto : '',
            asesor: filtros.asesor.trim(),
            fecha_desde: fechaFiltroValida(fechaDesde) ? fechaDesde : '',
            fecha_hasta: fechaFiltroValida(fechaHasta) ? fechaHasta : '',
            enviado: booleanoFiltro(filtros.enviado)
        };
    }

    function normalizarFiltrosAses(filtros: FiltrosAses): FiltrosAses {
        return {
            status: booleanoFiltro(filtros.status),
            sexo:
                filtros.sexo === 'hombre' ||
                filtros.sexo === 'mujer' ||
                filtros.sexo === 'sin_definir'
                    ? filtros.sexo
                    : '',
            con_designaciones: booleanoFiltro(filtros.con_designaciones)
        };
    }

    function normalizarFiltrosReg(filtros: FiltrosReg): FiltrosReg {
        const anioFiltro = (valor: string): string => {
            const texto = valor.trim();
            return /^\d{4}$/.test(texto) && Number(texto) >= 2000 && Number(texto) <= 2099
                ? texto
                : '';
        };
        const numeroFiltro = (valor: string): string => {
            const texto = valor.trim();
            return /^\d+$/.test(texto) ? String(Number(texto)) : '';
        };
        const tipo = ['1', '2', '3'].includes(filtros.tipodevictima.trim())
            ? filtros.tipodevictima.trim()
            : '';
        const sexo = filtros.sexo === 'Hombre' || filtros.sexo === 'Mujer' ? filtros.sexo : '';
        return {
            buscar: filtros.buscar.trim(),
            con_registro: booleanoFiltro(filtros.con_registro),
            info_gob: filtros.info_gob.trim(),
            controlr: anioFiltro(filtros.controlr),
            municipio: filtros.municipio.trim(),
            numeroexpediente_desde: numeroFiltro(filtros.numeroexpediente_desde),
            numeroexpediente_hasta: numeroFiltro(filtros.numeroexpediente_hasta),
            anio_expediente: anioFiltro(filtros.anio_expediente),
            tipodevictima: tipo,
            sexo
        };
    }

    function leerFiltrosGuardados<T extends Record<string, string>>(llave: string, base: T): T {
        const resultado: T = { ...base };
        try {
            const guardado = window.localStorage.getItem(llave);
            if (!guardado) return resultado;
            const valores: unknown = JSON.parse(guardado);
            if (!valores || typeof valores !== 'object') return resultado;
            for (const clave of Object.keys(base) as (keyof T)[]) {
                const valor = (valores as Record<string, unknown>)[String(clave)];
                if (typeof valor === 'string') resultado[clave] = valor as T[keyof T];
            }
        } catch {
            return { ...base };
        }
        return resultado;
    }

    function guardarFiltros(llave: string, valor: Record<string, string>) {
        try {
            window.localStorage.setItem(llave, JSON.stringify(valor));
        } catch {
            // Si el almacenamiento local no está disponible se conserva en memoria.
        }
    }

    function cargarFiltrosGuardados() {
        filtrosFuds = normalizarFiltrosFuds(
            leerFiltrosGuardados(CLAVE_FILTROS_FUDS, filtrosFudsVacios())
        );
        filtrosDes = normalizarFiltrosDes(
            leerFiltrosGuardados(CLAVE_FILTROS_DES, filtrosDesVacios())
        );
        filtrosAses = normalizarFiltrosAses(
            leerFiltrosGuardados(CLAVE_FILTROS_ASES, filtrosAsesVacios())
        );
        filtrosReg = normalizarFiltrosReg(
            leerFiltrosGuardados(CLAVE_FILTROS_REG, filtrosRegVacios())
        );
        filtrosColumnasReg = leerFiltrosGuardados(
            CLAVE_FILTROS_REG_COLUMNAS,
            filtrosColumnasRegVacios()
        );
    }

    function validarRangoFechas(desde: string, hasta: string): string | null {
        if (desde && hasta && desde > hasta) {
            return 'La fecha "Desde" no puede ser posterior a la fecha "Hasta".';
        }
        return null;
    }

    function validarEdadFiltro(valor: string | null | undefined): string | null {
        const texto = (valor ?? '').trim();
        if (!texto) return null;
        if (!/^\d+$/.test(texto)) {
            return 'La edad debe ser un número entero entre 0 y 150 años.';
        }
        const numero = Number(texto);
        if (!Number.isInteger(numero) || numero < 0 || numero > 150) {
            return 'La edad debe ser un número entero entre 0 y 150 años.';
        }
        return null;
    }

    function validarFiltrosFuds(): string | null {
        const year = filtrosFuds.year.trim();
        if (year) {
            if (!/^\d{4}$/.test(year)) {
                return 'Capture un año válido de 4 dígitos (2000–2099).';
            }
            const numero = Number(year);
            if (!Number.isInteger(numero) || numero < 2000 || numero > 2099) {
                return 'El año debe estar entre 2000 y 2099.';
            }
        }
        const errorEdadMin = validarEdadFiltro(filtrosFuds.edad_min);
        if (errorEdadMin) return errorEdadMin;
        const errorEdadMax = validarEdadFiltro(filtrosFuds.edad_max);
        if (errorEdadMax) return errorEdadMax;
        const edadMin = normalizarEdadFiltro(filtrosFuds.edad_min);
        const edadMax = normalizarEdadFiltro(filtrosFuds.edad_max);
        if (edadMin && edadMax && Number(edadMin) > Number(edadMax)) {
            return 'La edad mínima no puede ser mayor que la edad máxima';
        }
        return validarRangoFechas(filtrosFuds.fecha_desde.trim(), filtrosFuds.fecha_hasta.trim());
    }

    function alternarPanelFiltros(pestana: Pestana) {
        menuColumnas = null;
        filtrosAbiertos = filtrosAbiertos === pestana ? null : pestana;
    }

    function cerrarPanelFiltros() {
        filtrosAbiertos = null;
    }

    function aplicarFiltrosFuds() {
        const error = validarFiltrosFuds();
        if (error) {
            app.avisar(error, 'error');
            return;
        }
        filtrosFuds = normalizarFiltrosFuds(filtrosFuds);
        guardarFiltros(CLAVE_FILTROS_FUDS, filtrosFuds);
        filtrosAbiertos = null;
        fudPagina = 1;
        void cargarFuds();
    }

    function limpiarFiltrosFuds() {
        filtrosFuds = filtrosFudsVacios();
        guardarFiltros(CLAVE_FILTROS_FUDS, filtrosFuds);
        fudPagina = 1;
        void cargarFuds();
    }

    function aplicarFiltrosDes() {
        const error = validarRangoFechas(
            filtrosDes.fecha_desde.trim(),
            filtrosDes.fecha_hasta.trim()
        );
        if (error) {
            app.avisar(error, 'error');
            return;
        }
        filtrosDes = normalizarFiltrosDes(filtrosDes);
        guardarFiltros(CLAVE_FILTROS_DES, filtrosDes);
        filtrosAbiertos = null;
        desPagina = 1;
        void cargarDesignaciones();
    }

    function limpiarFiltrosAvanzadosDes() {
        filtrosDes = filtrosDesVacios();
        guardarFiltros(CLAVE_FILTROS_DES, filtrosDes);
        desPagina = 1;
        void cargarDesignaciones();
    }

    function aplicarFiltrosAses() {
        filtrosAses = normalizarFiltrosAses(filtrosAses);
        guardarFiltros(CLAVE_FILTROS_ASES, filtrosAses);
        filtrosAbiertos = null;
        asesPagina = 1;
        void cargarAsesores();
    }

    function limpiarFiltrosAvanzadosAses() {
        filtrosAses = filtrosAsesVacios();
        guardarFiltros(CLAVE_FILTROS_ASES, filtrosAses);
        asesPagina = 1;
        void cargarAsesores();
    }

    function validarFiltrosReg(): string | null {
        for (const [etiqueta, valor] of [
            ['CONTROLR', filtrosReg.controlr],
            ['Año de expediente', filtrosReg.anio_expediente]
        ]) {
            const anio = valor.trim();
            if (!anio) continue;
            if (!/^\d{4}$/.test(anio)) {
                return `Seleccione un ${etiqueta} válido de 4 dígitos.`;
            }
            const numero = Number(anio);
            if (!Number.isInteger(numero) || numero < 2000 || numero > 2099) {
                return `El ${etiqueta} debe estar entre 2000 y 2099.`;
            }
        }
        for (const [etiqueta, valor] of [
            ['No. expediente desde', filtrosReg.numeroexpediente_desde],
            ['No. expediente hasta', filtrosReg.numeroexpediente_hasta]
        ]) {
            const numero = valor.trim();
            if (numero && !/^\d+$/.test(numero)) {
                return `${etiqueta} debe ser un número entero mayor o igual a 0.`;
            }
        }
        const desde = filtrosReg.numeroexpediente_desde.trim();
        const hasta = filtrosReg.numeroexpediente_hasta.trim();
        if (desde && hasta && Number(desde) > Number(hasta)) {
            return 'El rango de No. expediente no es válido: el valor inicial supera al final.';
        }
        return null;
    }

    function aplicarFiltrosReg() {
        const error = validarFiltrosReg();
        if (error) {
            app.avisar(error, 'error');
            return;
        }
        filtrosReg = normalizarFiltrosReg(filtrosReg);
        guardarFiltros(CLAVE_FILTROS_REG, filtrosReg);
        filtrosAbiertos = null;
        regPagina = 1;
        void cargarRegistros();
    }

    function limpiarFiltrosReg() {
        filtrosReg = { ...filtrosRegVacios(), buscar: filtrosReg.buscar };
        filtrosColumnasReg = filtrosColumnasRegVacios();
        guardarFiltros(CLAVE_FILTROS_REG, filtrosReg);
        guardarFiltros(CLAVE_FILTROS_REG_COLUMNAS, filtrosColumnasReg);
        regPagina = 1;
        void cargarRegistros();
    }

    function construirParametrosFuds(): URLSearchParams {
        const parametros = new URLSearchParams();
        const buscar = fudBuscar.trim();
        if (buscar) parametros.set('buscar', buscar);
        const filtros = normalizarFiltrosFuds(filtrosFuds);
        if (filtros.year) parametros.set('year', filtros.year);
        if (filtros.edad_min) parametros.set('edad_min', filtros.edad_min);
        if (filtros.edad_max) parametros.set('edad_max', filtros.edad_max);
        if (filtros.sexo_victima) parametros.set('sexo_victima', filtros.sexo_victima);
        if (filtros.tipovictima) parametros.set('tipovictima', filtros.tipovictima);
        if (filtros.municipio_hechos) parametros.set('municipio_hechos', filtros.municipio_hechos);
        if (filtros.delito) parametros.set('delito', filtros.delito);
        if (filtros.asesor) parametros.set('asesor', filtros.asesor);
        if (filtros.fecha_desde) parametros.set('fecha_desde', filtros.fecha_desde);
        if (filtros.fecha_hasta) parametros.set('fecha_hasta', filtros.fecha_hasta);
        if (filtros.con_documentos) parametros.set('con_documentos', filtros.con_documentos);
        if (filtros.con_asesor) parametros.set('con_asesor', filtros.con_asesor);
        parametros.set('pagina', String(fudPagina));
        parametros.set('tamano', String(TAMANO));
        return parametros;
    }

    function construirParametrosDesignaciones(): URLSearchParams {
        const parametros = new URLSearchParams();
        const buscar = desBuscar.trim();
        if (buscar) parametros.set('buscar', buscar);
        const fudId = desFiltroFudId.trim();
        if (fudId && /^\d+$/.test(fudId)) parametros.set('fud_id', fudId);
        const filtros = normalizarFiltrosDes(filtrosDes);
        if (filtros.status) parametros.set('status', filtros.status);
        if (filtros.asunto) parametros.set('asunto', filtros.asunto);
        if (filtros.asesor) parametros.set('asesor', filtros.asesor);
        if (filtros.fecha_desde) parametros.set('fecha_desde', filtros.fecha_desde);
        if (filtros.fecha_hasta) parametros.set('fecha_hasta', filtros.fecha_hasta);
        if (filtros.enviado) parametros.set('enviado', filtros.enviado);
        parametros.set('pagina', String(desPagina));
        parametros.set('tamano', String(TAMANO));
        return parametros;
    }

    function construirParametrosAsesores(): URLSearchParams {
        const parametros = new URLSearchParams();
        const buscar = asesBuscar.trim();
        if (buscar) parametros.set('buscar', buscar);
        const filtros = normalizarFiltrosAses(filtrosAses);
        if (filtros.status) parametros.set('status', filtros.status);
        if (filtros.sexo) parametros.set('sexo', filtros.sexo);
        if (filtros.con_designaciones) {
            parametros.set('con_designaciones', filtros.con_designaciones);
        }
        parametros.set('pagina', String(asesPagina));
        parametros.set('tamano', String(TAMANO));
        return parametros;
    }

    function construirParametrosRegistros(): URLSearchParams {
        const parametros = new URLSearchParams();
        const filtros = normalizarFiltrosReg(filtrosReg);
        if (filtros.buscar) parametros.set('buscar', filtros.buscar);
        if (filtros.con_registro) parametros.set('con_registro', filtros.con_registro);
        if (filtros.info_gob) parametros.set('info_gob', filtros.info_gob);
        if (filtros.controlr) parametros.set('controlr', filtros.controlr);
        if (filtros.municipio) parametros.set('municipio', filtros.municipio);
        if (filtros.numeroexpediente_desde) {
            parametros.set('numeroexpediente_desde', filtros.numeroexpediente_desde);
        }
        if (filtros.numeroexpediente_hasta) {
            parametros.set('numeroexpediente_hasta', filtros.numeroexpediente_hasta);
        }
        if (filtros.anio_expediente) {
            parametros.set('anio_expediente', filtros.anio_expediente);
        }
        if (filtros.tipodevictima) parametros.set('tipodevictima', filtros.tipodevictima);
        if (filtros.sexo) parametros.set('sexo', filtros.sexo);
        for (const columna of COLUMNAS_REG) {
            const valor = (filtrosColumnasReg[columna.clave] ?? '').trim();
            if (valor) parametros.set(`col_${columna.clave}`, valor);
        }
        parametros.set('pagina', String(regPagina));
        parametros.set('tamano', String(TAMANO));
        return parametros;
    }

    // ------------------------------------------------------------------
    // Pestañas y búsquedas con retardo
    // ------------------------------------------------------------------

    function cambiarPestana(pestana: Pestana) {
        if (!pestanasPermitidas.includes(pestana)) return;
        menuColumnas = null;
        filtrosAbiertos = null;
        pestanaActiva = pestana;
        if (pestana === 'designaciones' && !desIniciado) {
            desIniciado = true;
            void cargarDesignaciones();
        } else if (pestana === 'asesores' && !asesIniciado) {
            asesIniciado = true;
            void cargarAsesores();
        } else if (pestana === 'registro' && !regIniciado) {
            regIniciado = true;
            void cargarRegistros();
        } else if (pestana === 'historial' && !histIniciado) {
            histIniciado = true;
            void cargarHistorial();
        }
    }

    function programarBusquedaFuds() {
        if (temporizadorFuds) clearTimeout(temporizadorFuds);
        temporizadorFuds = setTimeout(() => {
            temporizadorFuds = null;
            buscarFuds();
        }, 350);
    }

    function programarBusquedaDes() {
        if (temporizadorDes) clearTimeout(temporizadorDes);
        temporizadorDes = setTimeout(() => {
            temporizadorDes = null;
            buscarDes();
        }, 350);
    }

    function programarBusquedaAses() {
        if (temporizadorAses) clearTimeout(temporizadorAses);
        temporizadorAses = setTimeout(() => {
            temporizadorAses = null;
            buscarAses();
        }, 350);
    }

    function programarBusquedaReg() {
        if (temporizadorReg) clearTimeout(temporizadorReg);
        temporizadorReg = setTimeout(() => {
            temporizadorReg = null;
            buscarReg();
        }, 350);
    }

    function actualizarFiltroColumnaReg(clave: string, valor: string) {
        filtrosColumnasReg = { ...filtrosColumnasReg, [clave]: valor };
        programarBusquedaReg();
    }

    function programarBusquedaHist() {
        if (temporizadorHist) clearTimeout(temporizadorHist);
        temporizadorHist = setTimeout(() => {
            temporizadorHist = null;
            buscarHist();
        }, 350);
    }

    // ------------------------------------------------------------------
    // Pestaña FUDs: listado
    // ------------------------------------------------------------------

    function normalizarFilaFud(crudo: Record<string, unknown>): FilaFud {
        const texto = (clave: string): string => {
            const valor = crudo[clave];
            return valor === null || valor === undefined ? '' : String(valor).trim();
        };
        const nombre =
            texto('nombre_completo') ||
            [texto('nombre_victima'), texto('apellido1_victima'), texto('apellido2_victima')]
                .filter(Boolean)
                .join(' ');
        const municipio =
            texto('municipio') ||
            texto('municipio_victima') ||
            texto('municipio_hechos') ||
            texto('municipio_domi');
        const carpeta = texto('carpeta') || texto('carpeta_insti');
        const delito =
            texto('delito') || texto('delito_insti') || texto('delito_proceso_pj');
        const asesor = texto('asesor') || texto('asesor_actual');
        const registradoPor = texto('registrado_por') || texto('usuario_nombre');
        const curp = texto('curp') || texto('curp_victima') || texto('CURP_solicitante');
        const sexo = texto('sexo') || texto('sexo_victima');
        const tipoVictima = texto('tipo_victima') || texto('tipovictima');
        const edadCruda = crudo.edad_victima;
        const edad =
            typeof edadCruda === 'number' && Number.isFinite(edadCruda)
                ? edadCruda
                : typeof edadCruda === 'string' && edadCruda.trim()
                  ? edadCruda.trim()
                  : null;
        const registro = texto('registro');
        return {
            id: Number(crudo.id),
            unico: texto('unico') || null,
            folioFUD: texto('folioFUD') || null,
            registro: registro && registro !== '0' ? registro : null,
            registro_clave: texto('registro_clave') || null,
            fecha: texto('fecha') || null,
            nombre_completo: nombre || null,
            curp: curp || null,
            sexo: sexo || null,
            edad_victima: edad,
            tipo_victima: tipoVictima || null,
            municipio: municipio || null,
            carpeta: carpeta || null,
            delito: delito || null,
            asesor: asesor || null,
            registrado_por: registradoPor || null,
            status: (crudo.status as boolean | number | null | undefined) ?? null,
            created_at: texto('created_at') || null
        };
    }

    function normalizarFilaDesignacion(crudo: Record<string, unknown>): FilaDesignacion {
        const texto = (clave: string): string => {
            const valor = crudo[clave];
            return valor === null || valor === undefined ? '' : String(valor).trim();
        };
        const asesorId = crudo.asesor_id;
        return {
            id: Number(crudo.id),
            fud_id: Number(crudo.fud_id),
            unico: texto('unico') || texto('fud_unico') || null,
            victima: texto('victima') || texto('victima_nombre') || null,
            asesor:
                texto('asesor') ||
                texto('asesor_nombre') ||
                texto('servidor_publico_asignado') ||
                null,
            asesor_id:
                typeof asesorId === 'string' || typeof asesorId === 'number' ? asesorId : null,
            fecha: texto('fecha') || null,
            asunto: texto('asunto') || null,
            num_oficio_saj: texto('num_oficio_saj') || null,
            reg_oficialia: texto('reg_oficialia') || null,
            status: (crudo.status as boolean | number | null | undefined) ?? null,
            enviado: (crudo.enviado as boolean | number | null | undefined) ?? null,
            servidor_publico_asignado: texto('servidor_publico_asignado') || null,
            servidor_publico_reasignado: texto('servidor_publico_reasignado') || null,
            created_at: texto('created_at') || null
        };
    }

    async function cargarFuds(recargarEstado = true) {
        const solicitud = ++fudSolicitud;
        fudCargando = true;
        fudError = '';
        const parametros = construirParametrosFuds();
        try {
            const respuesta = await api<{
                total: number;
                pagina: number;
                tamano: number;
                elementos: Record<string, unknown>[];
            }>('GET', `/api/v1/fuds?${parametros.toString()}`);
            if (solicitud !== fudSolicitud) return;
            const paginasMax = totalPaginas(respuesta.total, TAMANO);
            if (fudPagina > paginasMax && respuesta.total > 0) {
                fudPagina = paginasMax;
                void cargarFuds();
                return;
            }
            fuds = respuesta.elementos.map(normalizarFilaFud);
            fudTotal = respuesta.total;
            fudListo = true;
            if (recargarEstado) await cargarEstadoFud();
        } catch (error) {
            if (solicitud !== fudSolicitud) return;
            fudError = String(error);
            app.avisar(fudError, 'error');
        } finally {
            if (solicitud === fudSolicitud) fudCargando = false;
        }
    }

    function buscarFuds() {
        if (temporizadorFuds) {
            clearTimeout(temporizadorFuds);
            temporizadorFuds = null;
        }
        fudPagina = 1;
        void cargarFuds();
    }

    function limpiarBusquedaFuds() {
        fudBuscar = '';
        buscarFuds();
    }

    function cambiarPaginaFuds(valor: number) {
        fudPagina = valor;
        void cargarFuds();
    }

    async function desactivarFud(fila: FilaFud) {
        const etiqueta = fila.unico || fila.folioFUD || `#${fila.id}`;
        if (
            !confirm(
                `¿Desactivar el FUD ${etiqueta}? No se eliminará del historial; dejará de estar activo.`
            )
        ) {
            return;
        }
        fudAccionandoId = fila.id;
        try {
            await api('DELETE', `/api/v1/fuds/${fila.id}`);
            const estado = await cargarEstadoFud();
            avisarResultadoFud('FUD desactivado', estado);
            await cargarFuds(false);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            fudAccionandoId = null;
        }
    }

    async function agregarFudAlRegistro(fila: FilaFud) {
        if (agregandoRegistroFudId !== null) return;
        agregandoRegistroFudId = fila.id;
        try {
            const respuesta = await api<{ id_db?: number }>(
                'POST',
                `/api/v1/fuds/${fila.id}/registro`,
                {}
            );
            const estado = await cargarEstadoFud();
            avisarResultadoFud(
                respuesta.id_db
                    ? `FUD agregado al Registro (${respuesta.id_db})`
                    : 'FUD agregado al Registro',
                estado
            );
            regIniciado = false;
            cambiarPestana('registro');
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            agregandoRegistroFudId = null;
        }
    }

    async function imprimirFud(fila: FilaFud) {
        if (imprimiendoFudId !== null) return;
        imprimiendoFudId = fila.id;
        try {
            const respuesta = await api<{ ok: boolean; nombre: string; ruta: string }>(
                'POST',
                `/api/v1/fuds/${fila.id}/pdf`,
                {}
            );
            if (!respuesta.ruta) return;
            app.avisar(`PDF guardado en ${respuesta.ruta}`);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            imprimiendoFudId = null;
        }
    }

    // ------------------------------------------------------------------
    // Pestaña FUDs: modal de alta y edición
    // ------------------------------------------------------------------

    function abrirNuevoFud() {
        editandoFudId = null;
        errorFormularioFud = '';
        errorCargaFud = '';
        curpPdfError = '';
        cargandoDetalleFud = false;
        const base = vacioFormFud();
        base.fecha = fechaHoy();
        formFud = base;
        jsonForm = vacioJsonForm();
        modalFud = true;
    }

    async function abrirEdicionFud(fila: { id: number }) {
        editandoFudId = fila.id;
        errorFormularioFud = '';
        errorCargaFud = '';
        curpPdfError = '';
        formFud = vacioFormFud();
        jsonForm = vacioJsonForm();
        modalFud = true;
        await cargarDetalleFud(fila.id);
    }

    async function cargarDetalleFud(id: number) {
        const solicitud = ++detalleFudSolicitud;
        cargandoDetalleFud = true;
        errorCargaFud = '';
        try {
            const detalle = await api<Record<string, unknown>>('GET', `/api/v1/fuds/${id}`);
            if (solicitud !== detalleFudSolicitud) return;
            aplicarDetalleFud(detalle);
            void cargarEstadoFud();
        } catch (error) {
            if (solicitud !== detalleFudSolicitud) return;
            errorCargaFud = String(error);
            app.avisar(errorCargaFud, 'error');
        } finally {
            if (solicitud === detalleFudSolicitud) cargandoDetalleFud = false;
        }
    }

    function reintentarDetalleFud() {
        if (editandoFudId !== null) void cargarDetalleFud(editandoFudId);
    }

    function aplicarDetalleFud(detalle: Record<string, unknown>) {
        const siguiente = vacioFormFud();
        for (const seccion of SECCIONES_FUD) {
            for (const campo of seccion.campos) {
                const valor = detalle[campo.clave];
                siguiente[campo.clave] =
                    campo.tipo === 'fecha' ? valorFecha(valor) : textoValor(valor);
            }
        }
        formFud = siguiente;

        const siguienteJson = vacioJsonForm();
        for (const campo of CAMPOS_JSON) {
            siguienteJson[campo.clave] = textoJsonDetalle(detalle[campo.clave]);
        }
        jsonForm = siguienteJson;
    }

    function cerrarModalFud() {
        if (guardandoFud || duplicandoFudId !== null) return;
        modalFud = false;
    }

    function calcularEdad(fechaNacimiento: string): number | null {
        const coincidencia = /^(\d{4})-(\d{2})-(\d{2})$/.exec(fechaNacimiento.trim());
        if (!coincidencia) return null;
        const anio = Number(coincidencia[1]);
        const mes = Number(coincidencia[2]);
        const dia = Number(coincidencia[3]);
        const nacimiento = new Date(anio, mes - 1, dia);
        if (Number.isNaN(nacimiento.getTime())) return null;
        const hoy = new Date();
        let edad = hoy.getFullYear() - nacimiento.getFullYear();
        const diferenciaMes = hoy.getMonth() - nacimiento.getMonth();
        if (
            diferenciaMes < 0 ||
            (diferenciaMes === 0 && hoy.getDate() < nacimiento.getDate())
        ) {
            edad--;
        }
        return edad >= 0 && edad <= 150 ? edad : null;
    }

    async function cargarCurpPdf(evento: Event) {
        const entrada = evento.currentTarget as HTMLInputElement;
        const archivo = entrada.files?.[0];
        entrada.value = '';
        if (!archivo) return;
        curpPdfError = '';
        if (archivo.size === 0) {
            curpPdfError = 'El archivo está vacío.';
            return;
        }
        if (archivo.size > TAMANO_MAXIMO_ARCHIVO) {
            curpPdfError = 'El archivo supera el límite de 10 MiB.';
            return;
        }
        curpPdfCargando = true;
        try {
            const bytes = new Uint8Array(await archivo.arrayBuffer());
            const datos = await invokeBinario<{
                nombre?: string;
                apellido1?: string;
                apellido2?: string;
                fecha_nacimiento?: string;
                curp?: string;
                sexo?: string;
                pais?: string;
                entidad?: string;
                municipio?: string;
            }>('fud_leer_curp_binario', {}, bytes);
            let asignados = 0;
            if (datos.nombre) {
                formFud.nombre_victima = datos.nombre;
                asignados++;
            }
            if (datos.apellido1) {
                formFud.apellido1_victima = datos.apellido1;
                asignados++;
            }
            if (datos.apellido2) {
                formFud.apellido2_victima = datos.apellido2;
                asignados++;
            }
            if (datos.fecha_nacimiento) {
                formFud.nacimiento_victima = datos.fecha_nacimiento;
                asignados++;
                const edad = calcularEdad(datos.fecha_nacimiento);
                if (edad !== null) {
                    formFud.edad_victima = String(edad);
                    asignados++;
                }
            }
            if (datos.curp) {
                formFud.curp_victima = datos.curp.toUpperCase();
                asignados++;
            }
            const sexoTexto = (datos.sexo ?? '').trim().toUpperCase();
            let sexo = '';
            if (sexoTexto.startsWith('H') || sexoTexto === 'MASCULINO') {
                sexo = 'Hombre';
            } else if (sexoTexto.startsWith('M') || sexoTexto === 'FEMENINO') {
                sexo = 'Mujer';
            } else {
                const letraCurp = (datos.curp ?? '').trim().toUpperCase()[10];
                if (letraCurp === 'H') sexo = 'Hombre';
                else if (letraCurp === 'M') sexo = 'Mujer';
            }
            if (sexo) {
                formFud.sexo_victima = sexo;
                asignados++;
            }
            if (datos.pais) {
                formFud.pais_victima = datos.pais;
                asignados++;
            }
            if (datos.entidad) {
                formFud.entidad_victima = datos.entidad;
                asignados++;
            }
            if (datos.municipio) {
                formFud.municipio_victima = datos.municipio;
                asignados++;
            }
            if (asignados === 0) {
                throw new Error('No se pudieron extraer datos del PDF de CURP');
            }
            app.avisar('Datos de la víctima cargados desde el PDF de CURP');
        } catch (error) {
            curpPdfError = String(error);
            app.avisar(curpPdfError, 'error');
        } finally {
            curpPdfCargando = false;
        }
    }

    function parsearJsonCampo(
        texto: string
    ): { ok: true; valor: unknown } | { ok: false; error: string } {
        try {
            const valor: unknown = JSON.parse(texto);
            if (valor === null || typeof valor !== 'object') {
                return { ok: false, error: 'Debe ser un objeto o arreglo JSON' };
            }
            return { ok: true, valor };
        } catch {
            return { ok: false, error: 'JSON inválido' };
        }
    }

    function errorJsonCampo(texto: string): string {
        const limpio = texto.trim();
        if (!limpio) return '';
        const resultado = parsearJsonCampo(limpio);
        return resultado.ok ? '' : resultado.error;
    }

    function objetoJsonCampo(
        texto: string
    ): { ok: true; valor: Record<string, unknown> } | { ok: false } {
        const limpio = texto.trim();
        if (!limpio) return { ok: true, valor: {} };
        try {
            const valor: unknown = JSON.parse(limpio);
            if (valor === null || typeof valor !== 'object' || Array.isArray(valor)) {
                return { ok: false };
            }
            return { ok: true, valor: valor as Record<string, unknown> };
        } catch {
            return { ok: false };
        }
    }

    function servicioMedicoMarcado(valor: unknown): boolean {
        return (
            valor === true ||
            valor === 1 ||
            valor === '1' ||
            valor === 'true' ||
            valor === 'si' ||
            valor === 'sí' ||
            valor === 'on'
        );
    }

    const serviciosMedicos = $derived.by(() => {
        const resultado = objetoJsonCampo(jsonForm.serMedico_dano);
        if (!resultado.ok) return { invalido: true, seleccionados: new Set<string>() };
        const seleccionados = new Set(
            SERVICIOS_MEDICOS.filter((servicio) =>
                servicioMedicoMarcado(resultado.valor[servicio.clave])
            ).map((servicio) => servicio.clave)
        );
        return { invalido: false, seleccionados };
    });

    function alternarServicioMedico(clave: string) {
        const resultado = objetoJsonCampo(jsonForm.serMedico_dano);
        if (!resultado.ok) return;
        const objeto = { ...resultado.valor };
        if (servicioMedicoMarcado(objeto[clave])) delete objeto[clave];
        else objeto[clave] = true;
        jsonForm.serMedico_dano =
            Object.keys(objeto).length > 0 ? JSON.stringify(objeto) : '';
    }

    const danosJson = $derived.by(() => {
        const resultado = {} as Record<DanoCampo, EstadoDano>;
        for (const dano of DANOS_FORM) {
            const parseo = objetoJsonCampo(jsonForm[dano.campo]);
            if (!parseo.ok) {
                resultado[dano.campo] = {
                    invalido: true,
                    seleccionados: new Set<string>(),
                    descripcion: ''
                };
                continue;
            }
            const opciones = [
                dano.opcionPrincipal,
                ...dano.grupos.flatMap((grupo) => grupo.opciones)
            ];
            const seleccionados = new Set(
                opciones
                    .filter((opcion) => servicioMedicoMarcado(parseo.valor[opcion.clave]))
                    .map((opcion) => opcion.clave)
            );
            const descripcionValor = parseo.valor.opcDesc;
            const descripcion =
                typeof descripcionValor === 'string'
                    ? descripcionValor
                    : descripcionValor == null
                      ? ''
                      : String(descripcionValor);
            resultado[dano.campo] = { invalido: false, seleccionados, descripcion };
        }
        return resultado;
    });

    function actualizarDano(
        campo: DanoCampo,
        cambio: (objeto: Record<string, unknown>) => void
    ) {
        const parseo = objetoJsonCampo(jsonForm[campo]);
        if (!parseo.ok) return;
        const objeto = { ...parseo.valor };
        cambio(objeto);
        jsonForm[campo] = Object.keys(objeto).length > 0 ? JSON.stringify(objeto) : '';
    }

    function alternarOpcionDano(campo: DanoCampo, clave: string) {
        actualizarDano(campo, (objeto) => {
            if (servicioMedicoMarcado(objeto[clave])) delete objeto[clave];
            else objeto[clave] = true;
        });
    }

    function manejarDescripcionDano(campo: DanoCampo, evento: Event) {
        const objetivo = evento.currentTarget as HTMLTextAreaElement | null;
        if (!objetivo) return;
        actualizarDano(campo, (objeto) => {
            if (objetivo.value.trim()) objeto.opcDesc = objetivo.value;
            else delete objeto.opcDesc;
        });
    }

    type RutaJson = string[];
    type EntradaJsonCache = { texto: string; valor: Record<string, unknown> | null };
    const cacheJsonCampo = new Map<JsonCampo, EntradaJsonCache>();

    function leerObjetoJsonCampo(campo: JsonCampo): Record<string, unknown> | null {
        const texto = jsonForm[campo];
        const previo = cacheJsonCampo.get(campo);
        if (previo && previo.texto === texto) return previo.valor;
        const resultado = objetoJsonCampo(texto);
        const valor = resultado.ok ? resultado.valor : null;
        cacheJsonCampo.set(campo, { texto, valor });
        return valor;
    }

    function leerValorJson(campo: JsonCampo, ruta: RutaJson): unknown {
        const valor = leerObjetoJsonCampo(campo);
        if (!valor) return undefined;
        let actual: unknown = valor;
        for (const clave of ruta) {
            if (actual === null || typeof actual !== 'object' || Array.isArray(actual)) {
                return undefined;
            }
            actual = (actual as Record<string, unknown>)[clave];
        }
        return actual;
    }

    function textoJsonValor(valor: unknown): string {
        if (valor === null || valor === undefined) return '';
        return typeof valor === 'object' ? '' : String(valor);
    }

    function valorOpcionCoincide(actual: unknown, opcion: string): boolean {
        if (actual === true) return opcion === '1';
        if (actual === false) return opcion === '0';
        return textoJsonValor(actual) === opcion;
    }

    function guardarValorJson(campo: JsonCampo, ruta: RutaJson, valor: unknown) {
        const raiz = leerObjetoJsonCampo(campo);
        if (!raiz || ruta.length === 0) return;
        let actual = raiz;
        for (let indice = 0; indice < ruta.length - 1; indice++) {
            const clave = ruta[indice];
            if (
                !actual[clave] ||
                typeof actual[clave] !== 'object' ||
                Array.isArray(actual[clave])
            ) {
                actual[clave] = {};
            }
            actual = actual[clave] as Record<string, unknown>;
        }
        actual[ruta[ruta.length - 1]] = valor;
        const texto = Object.keys(raiz).length > 0 ? JSON.stringify(raiz) : '';
        jsonForm[campo] = texto;
        cacheJsonCampo.set(campo, { texto, valor: raiz });
    }

    function textoEvento(evento: Event): string {
        const objetivo = evento.currentTarget as
            | HTMLInputElement
            | HTMLTextAreaElement
            | HTMLSelectElement
            | null;
        return objetivo?.value ?? '';
    }

    function actualizarTextoJson(campo: JsonCampo, ruta: RutaJson, evento: Event) {
        guardarValorJson(campo, ruta, textoEvento(evento));
    }

    function leerListaJson(campo: JsonCampo, ruta: RutaJson): Record<string, unknown>[] {
        const valor = leerValorJson(campo, ruta);
        if (!Array.isArray(valor)) return [];
        return valor.map((item) =>
            item && typeof item === 'object' && !Array.isArray(item)
                ? (item as Record<string, unknown>)
                : {}
        );
    }

    function guardarListaJson(
        campo: JsonCampo,
        ruta: RutaJson,
        lista: Record<string, unknown>[]
    ) {
        guardarValorJson(campo, ruta, lista);
    }

    function actualizarCeldaLista(
        campo: JsonCampo,
        ruta: RutaJson,
        indice: number,
        clave: string,
        valor: unknown
    ) {
        const lista = leerListaJson(campo, ruta).map((fila) => ({ ...fila }));
        if (!lista[indice]) return;
        lista[indice][clave] = valor;
        guardarListaJson(campo, ruta, lista);
    }

    function agregarFilaLista(
        campo: JsonCampo,
        ruta: RutaJson,
        fila: Record<string, unknown>
    ) {
        guardarListaJson(campo, ruta, [
            ...leerListaJson(campo, ruta).map((item) => ({ ...item })),
            fila
        ]);
    }

    function eliminarFilaLista(campo: JsonCampo, ruta: RutaJson, indice: number) {
        guardarListaJson(
            campo,
            ruta,
            leerListaJson(campo, ruta).filter((_, posicion) => posicion !== indice)
        );
    }

    function listaContiene(campo: JsonCampo, ruta: RutaJson, valor: string): boolean {
        const actual = leerValorJson(campo, ruta);
        return Array.isArray(actual) && actual.some((item) => String(item) === valor);
    }

    function alternarValorListaJson(campo: JsonCampo, ruta: RutaJson, valor: string) {
        const actual = leerValorJson(campo, ruta);
        const lista = Array.isArray(actual) ? actual.map((item) => String(item)) : [];
        const indice = lista.indexOf(valor);
        if (indice >= 0) lista.splice(indice, 1);
        else lista.push(valor);
        guardarValorJson(campo, ruta, lista);
    }

    function leerListaRedes(): Record<string, unknown>[] {
        const resultado = objetoJsonCampo(jsonForm.redescontex);
        if (!resultado.ok) return [];
        const valor = Array.isArray(resultado.valor.RedesDeApoyo)
            ? resultado.valor.RedesDeApoyo
            : resultado.valor.items;
        return Array.isArray(valor)
            ? valor.map((item) =>
                  item && typeof item === 'object' && !Array.isArray(item)
                      ? (item as Record<string, unknown>)
                      : {}
              )
            : [];
    }

    function guardarListaRedes(lista: Record<string, unknown>[]) {
        const resultado = objetoJsonCampo(jsonForm.redescontex);
        if (!resultado.ok) return;
        const objeto: Record<string, unknown> = { ...resultado.valor, RedesDeApoyo: lista };
        delete objeto.items;
        jsonForm.redescontex = JSON.stringify(objeto);
    }

    function actualizarCeldaRedes(indice: number, clave: string, valor: unknown) {
        const lista = leerListaRedes().map((fila) => ({ ...fila }));
        if (!lista[indice]) return;
        lista[indice][clave] = valor;
        guardarListaRedes(lista);
    }

    function agregarRed() {
        guardarListaRedes([
            ...leerListaRedes().map((item) => ({ ...item })),
            { nom: '', rela: '', telef: '', dir: '', tipo: '', ref: '' }
        ]);
    }

    function quitarRed(indice: number) {
        guardarListaRedes(leerListaRedes().filter((_, posicion) => posicion !== indice));
    }

    function leerPlanIndividual(): { invalido: boolean; filas: Record<string, unknown>[] } {
        const texto = jsonForm.plan_indi.trim();
        if (!texto) return { invalido: false, filas: [] };
        try {
            const valor: unknown = JSON.parse(texto);
            if (!Array.isArray(valor)) return { invalido: true, filas: [] };
            return {
                invalido: false,
                filas: valor.map((item) =>
                    item && typeof item === 'object' && !Array.isArray(item)
                        ? (item as Record<string, unknown>)
                        : {}
                )
            };
        } catch {
            return { invalido: true, filas: [] };
        }
    }

    function actualizarCeldaPlan(indice: number, clave: string, valor: unknown) {
        const plan = leerPlanIndividual();
        if (plan.invalido || !plan.filas[indice]) return;
        const filas = plan.filas.map((fila) => ({ ...fila }));
        filas[indice][clave] = valor;
        jsonForm.plan_indi = JSON.stringify(filas);
    }

    function inicializarPlanIndividual() {
        jsonForm.plan_indi = JSON.stringify(
            AMBITOS_PLAN.map((ambito) => ({ ambito, Servicio: null, Identificacion: null }))
        );
    }

    function inicializarEgresos() {
        guardarValorJson(
            'contexto',
            ['EgresosMensuales'],
            EGRESOS_BASE.map((fuente) => ({ fuente, fuente_cantidad: '', fuente_obs: '' }))
        );
    }

    function construirCuerpoFud():
        | { cuerpo: Record<string, unknown> }
        | { error: string } {
        const cuerpo: Record<string, unknown> = {};
        const invalidos: string[] = [];
        for (const campo of CAMPOS_TEXTO) {
            // El número único no se modifica durante la edición.
            if (editandoFudId !== null && campo === 'unico') continue;
            const valor = formFud[campo].trim();
            const maximo = LONGITUDES_TEXTO_FUD[campo];
            if (maximo && valor.length > maximo) {
                invalidos.push(
                    `${ETIQUETAS_TEXTO_FUD[campo] ?? campo}: máximo ${maximo} caracteres (actual ${valor.length})`
                );
                continue;
            }
            if (valor) cuerpo[campo] = valor;
        }

        for (const campo of CAMPOS_JSON) {
            const texto = jsonForm[campo.clave].trim();
            if (!texto) {
                cuerpo[campo.clave] = null;
                continue;
            }
            const resultado = parsearJsonCampo(texto);
            if (!resultado.ok) {
                invalidos.push(`${campo.etiqueta}: ${resultado.error}`);
            } else {
                cuerpo[campo.clave] = resultado.valor;
            }
        }

        if (invalidos.length > 0) {
            return { error: `Corrija los campos antes de guardar. ${invalidos.join('; ')}.` };
        }
        return { cuerpo };
    }

    async function duplicarFud(fila: {
        id: number;
        unico?: string | null;
        folioFUD?: string | null;
        nombre_victima?: string | null;
        apellido1_victima?: string | null;
        apellido2_victima?: string | null;
    }) {
        if (duplicandoFudId !== null) return;
        const referencia = fila.unico || fila.folioFUD || `#${fila.id}`;
        const nombre = [fila.nombre_victima, fila.apellido1_victima, fila.apellido2_victima]
            .filter(Boolean)
            .join(' ')
            .replace(/\s+/g, ' ')
            .trim();
        const mensaje = nombre
            ? `¿Quiere duplicar expediente?\nExpediente: ${referencia}\nNombre víctima: ${nombre}`
            : `¿Quiere duplicar expediente ${referencia}?`;
        if (!confirm(mensaje)) return;
        duplicandoFudId = fila.id;
        try {
            const respuesta = await api<{ id?: number; unico?: string }>(
                'POST',
                `/api/v1/fuds/${fila.id}/duplicar`,
                {}
            );
            const estado = await cargarEstadoFud();
            avisarResultadoFud(
                respuesta.unico
                    ? `Expediente duplicado: ${respuesta.unico}`
                    : 'Expediente duplicado',
                estado
            );
            if (editandoFudId === fila.id) modalFud = false;
            fudPagina = 1;
            await cargarFuds(false);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            duplicandoFudId = null;
        }
    }

    function duplicarFudActual() {
        if (editandoFudId === null) return;
        void duplicarFud({
            id: editandoFudId,
            unico: formFud.unico,
            folioFUD: formFud.folioFUD,
            nombre_victima: formFud.nombre_victima,
            apellido1_victima: formFud.apellido1_victima,
            apellido2_victima: formFud.apellido2_victima
        });
    }

    async function guardarFud() {
        if (guardandoFud) return;
        errorFormularioFud = '';
        const resultado = construirCuerpoFud();
        if ('error' in resultado) {
            errorFormularioFud = resultado.error;
            app.avisar(resultado.error, 'error');
            return;
        }

        guardandoFud = true;
        try {
            if (editandoFudId !== null) {
                await api('PUT', `/api/v1/fuds/${editandoFudId}`, resultado.cuerpo);
                const estado = await cargarEstadoFud();
                avisarResultadoFud('FUD actualizado', estado);
            } else {
                await api('POST', '/api/v1/fuds', resultado.cuerpo);
                const estado = await cargarEstadoFud();
                avisarResultadoFud('FUD creado', estado);
                fudPagina = 1;
            }
            modalFud = false;
            await cargarFuds(false);
        } catch (error) {
            errorFormularioFud = String(error);
            app.avisar(errorFormularioFud, 'error');
        } finally {
            guardandoFud = false;
        }
    }

    // ------------------------------------------------------------------
    // Documentos del FUD
    // ------------------------------------------------------------------

    function abrirDocs(fila: {
        id: number;
        unico?: string | null;
        folioFUD?: string | null;
    }) {
        docsFud = { id: fila.id, unico: fila.unico ?? null, folioFUD: fila.folioFUD ?? null };
        documentos = [];
        docsError = '';
        errorFormDoc = '';
        errorAccionDoc = '';
        arrastrandoDocs = false;
        docForm = { nombre_doc: '', comentario: '' };
        archivosDoc = [];
        docProgreso = '';
        vistaPreviaCargando = null;
        liberarVistaPrevia();
        modalDocs = true;
        void cargarEstadoFud();
        void cargarDocumentos();
    }

    function cerrarDocs() {
        if (vistaPrevia) {
            cerrarVistaPrevia();
            return;
        }
        if (docGuardando) {
            app.avisar('Espera a que termine la subida de documentos', 'error');
            return;
        }
        liberarVistaPrevia();
        modalDocs = false;
        docsFud = null;
        documentos = [];
        docsError = '';
        errorFormDoc = '';
        errorAccionDoc = '';
        arrastrandoDocs = false;
        archivosDoc = [];
        docProgreso = '';
        vistaPreviaCargando = null;
    }

    function normalizarDocumentosFud(lista: DocumentoFud[]): DocumentoFud[] {
        return lista.map((documento) => {
            const tieneArchivo = documento.tiene_archivo === true;
            const archivoMime =
                typeof documento.archivo_mime === 'string' && documento.archivo_mime.trim()
                    ? documento.archivo_mime.trim().toLowerCase()
                    : null;
            const mimePrevisualizable =
                archivoMime !== null && MIMES_ARCHIVO_PERMITIDOS.includes(archivoMime);
            return {
                ...documento,
                tiene_archivo: tieneArchivo,
                previsualizable:
                    documento.previsualizable === true || (tieneArchivo && mimePrevisualizable),
                archivo_mime: archivoMime,
                archivo_tamano:
                    typeof documento.archivo_tamano === 'number' ? documento.archivo_tamano : null,
                archivo_nombre:
                    typeof documento.archivo_nombre === 'string' ? documento.archivo_nombre : null
            };
        });
    }

    async function cargarDocumentos() {
        if (!docsFud) return;
        const solicitud = ++docsSolicitud;
        const fudId = docsFud.id;
        docsCargando = true;
        docsError = '';
        try {
            const respuesta = await api<{ elementos: DocumentoFud[] }>(
                'GET',
                `/api/v1/fuds/${fudId}/documentos`
            );
            if (solicitud !== docsSolicitud) return;
            documentos = normalizarDocumentosFud(respuesta.elementos ?? []);
        } catch (error) {
            if (solicitud !== docsSolicitud) return;
            docsError = String(error);
            app.avisar(docsError, 'error');
        } finally {
            if (solicitud === docsSolicitud) docsCargando = false;
        }
    }

    async function cargarDocumentosRegistro() {
        const fudId = idFudRegistro();
        const solicitud = ++documentosRegistroSolicitud;
        documentosRegistroError = '';
        if (fudId === null) {
            documentosRegistro = [];
            documentosRegistroCargando = false;
            return;
        }
        documentosRegistroCargando = true;
        try {
            const respuesta = await api<{ elementos: DocumentoFud[] }>(
                'GET',
                `/api/v1/fuds/${fudId}/documentos`
            );
            if (solicitud !== documentosRegistroSolicitud) return;
            documentosRegistro = normalizarDocumentosFud(respuesta.elementos ?? []);
        } catch (error) {
            if (solicitud !== documentosRegistroSolicitud) return;
            documentosRegistro = [];
            documentosRegistroError = String(error);
        } finally {
            if (solicitud === documentosRegistroSolicitud) documentosRegistroCargando = false;
        }
    }

    function formatearTamano(bytes: number | null | undefined): string {
        if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes < 0) {
            return 'Tamaño desconocido';
        }
        if (bytes < 1024) return `${bytes} B`;
        if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
        return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
    }

    function etiquetaMime(mime: string | null | undefined): string {
        const limpio = (mime ?? '').toLowerCase();
        const etiquetas: Record<string, string> = {
            'application/pdf': 'PDF',
            'image/png': 'PNG',
            'image/jpeg': 'JPG',
            'image/webp': 'WEBP',
            'image/gif': 'GIF'
        };
        return etiquetas[limpio] ?? (limpio || 'Archivo');
    }

    function esImagen(mime: string | null | undefined): boolean {
        return Boolean(mime && mime.toLowerCase().startsWith('image/'));
    }

    function tituloDocumento(documento: DocumentoFud): string {
        return (
            documento.nombre_doc ||
            documento.name ||
            documento.archivo_nombre ||
            `Documento ${documento.id}`
        );
    }

    function nombreArchivoDocumento(documento: DocumentoFud): string {
        return documento.archivo_nombre || documento.name || '';
    }

    function agregarArchivos(lista: File[]) {
        if (docGuardando) return;
        const rechazos: string[] = [];
        const nuevos: ArchivoDoc[] = [];
        for (const archivo of lista) {
            const nombre = archivo.name || 'archivo';
            const mime = (archivo.type || '').toLowerCase();
            if (!MIMES_ARCHIVO_PERMITIDOS.includes(mime)) {
                rechazos.push(`${nombre}: tipo no permitido (${mime || 'desconocido'})`);
                continue;
            }
            if (archivo.size === 0) {
                rechazos.push(`${nombre}: archivo vacío`);
                continue;
            }
            if (archivo.size > TAMANO_MAXIMO_ARCHIVO) {
                rechazos.push(
                    `${nombre}: supera el máximo de 10 MiB (${formatearTamano(archivo.size)})`
                );
                continue;
            }
            const yaEsta =
                archivosDoc.some(
                    (item) =>
                        item.nombre === nombre &&
                        item.tamano === archivo.size &&
                        item.archivo.lastModified === archivo.lastModified
                ) ||
                nuevos.some(
                    (item) =>
                        item.nombre === nombre &&
                        item.tamano === archivo.size &&
                        item.archivo.lastModified === archivo.lastModified
                );
            if (yaEsta) {
                rechazos.push(`${nombre}: ya está en la lista`);
                continue;
            }
            nuevos.push({
                id: `${Date.now()}-${Math.random().toString(36).slice(2)}`,
                archivo,
                nombre,
                tamano: archivo.size,
                mime
            });
        }
        if (nuevos.length > 0) archivosDoc = [...archivosDoc, ...nuevos];
        if (rechazos.length > 0) {
            errorFormDoc = `No se agregaron: ${rechazos.join('; ')}.`;
            app.avisar(errorFormDoc, 'error');
        } else if (lista.length > 0) {
            errorFormDoc = '';
        }
    }

    function seleccionarArchivos(evento: Event) {
        const entrada = evento.currentTarget as HTMLInputElement | null;
        if (!entrada || docGuardando) return;
        const archivos = Array.from(entrada.files ?? []);
        agregarArchivos(archivos);
        entrada.value = '';
    }

    function alArrastrarSobreDocs(evento: DragEvent) {
        evento.preventDefault();
        if (!docGuardando) arrastrandoDocs = true;
    }

    function alSalirArrastreDocs(evento: DragEvent) {
        const destino = evento.currentTarget as HTMLElement | null;
        if (!destino || !destino.contains(evento.relatedTarget as Node | null)) {
            arrastrandoDocs = false;
        }
    }

    function soltarArchivosDocs(evento: DragEvent) {
        evento.preventDefault();
        arrastrandoDocs = false;
        if (docGuardando) return;
        const archivos = Array.from(evento.dataTransfer?.files ?? []);
        if (archivos.length > 0) agregarArchivos(archivos);
        else errorFormDoc = 'El elemento soltado no contiene archivos.';
    }

    function quitarArchivo(id: string) {
        if (docGuardando) return;
        archivosDoc = archivosDoc.filter((item) => item.id !== id);
        if (archivosDoc.length === 0) errorFormDoc = '';
    }

    function quitarTodosArchivos() {
        if (docGuardando) return;
        archivosDoc = [];
        errorFormDoc = '';
    }

    async function subirArchivosDocumentos(fudId: number) {
        if (archivosDoc.length === 0) return;
        docGuardando = true;
        errorFormDoc = '';
        errorAccionDoc = '';
        const pendientes = [...archivosDoc];
        const exitosos = new Set<string>();
        const errores: string[] = [];
        try {
            for (let i = 0; i < pendientes.length; i++) {
                const item = pendientes[i];
                docProgreso = `${i + 1}/${pendientes.length}`;
                try {
                    const bytes = new Uint8Array(await item.archivo.arrayBuffer());
                    const meta: Record<string, unknown> = {
                        fud_id: fudId,
                        nombre: item.nombre,
                        mime: item.mime,
                        comentario: docForm.comentario.trim()
                    };
                    const nombreDoc = docForm.nombre_doc.trim();
                    if (nombreDoc) meta.nombre_doc = nombreDoc;
                    await invokeBinario('fud_subir_documento', meta, bytes);
                    exitosos.add(item.id);
                } catch (error) {
                    errores.push(`${item.nombre}: ${String(error)}`);
                }
            }
        } finally {
            docProgreso = '';
            docGuardando = false;
        }
        if (exitosos.size > 0) {
            archivosDoc = archivosDoc.filter((item) => !exitosos.has(item.id));
            if (archivosDoc.length === 0) {
                docForm = { nombre_doc: '', comentario: '' };
            }
            const estado = await cargarEstadoFud();
            if (errores.length === 0) {
                avisarResultadoFud(
                    exitosos.size === 1
                        ? 'Documento agregado'
                        : `${exitosos.size} documentos agregados`,
                    estado
                );
            }
            await cargarDocumentos();
        }
        if (errores.length > 0) {
            const resumen =
                exitosos.size > 0
                    ? `Se agregaron ${exitosos.size} archivo(s); fallaron ${errores.length}: ${errores.join(' · ')}`
                    : `No se pudieron agregar los archivos: ${errores.join(' · ')}`;
            errorFormDoc = resumen;
            app.avisar(resumen, 'error');
        }
    }

    async function agregarDocumento() {
        if (!docsFud || docGuardando) return;
        errorFormDoc = '';
        if (archivosDoc.length === 0) {
            errorFormDoc = 'Seleccione al menos un archivo PDF o imagen para agregar.';
            app.avisar(errorFormDoc, 'error');
            document.getElementById('docs-input-archivos')?.focus();
            return;
        }
        await subirArchivosDocumentos(docsFud.id);
    }

    function liberarVistaPrevia() {
        if (vistaPrevia?.url) {
            try {
                URL.revokeObjectURL(vistaPrevia.url);
            } catch {
                // Nada que liberar.
            }
        }
        vistaPrevia = null;
    }

    function cerrarVistaPrevia() {
        liberarVistaPrevia();
    }

    async function verDocumento(documento: DocumentoFud) {
        if (!docsFud || vistaPreviaCargando !== null) return;
        if (!(documento.tiene_archivo && documento.previsualizable)) {
            app.avisar('Este documento no tiene un archivo local previsualizable.', 'error');
            return;
        }
        const fudId = docsFud.id;
        vistaPreviaCargando = documento.id;
        try {
            const { meta: archivo, bytes } = await invokeRecibirBinario<{
                nombre?: string;
                mime?: string;
                tamano?: number;
            }>('fud_documento_archivo_binario', {
                fudId,
                documentoId: documento.id
            });
            const mime = String(archivo?.mime || documento.archivo_mime || '').toLowerCase();
            if (!bytes || bytes.length === 0) {
                throw new Error('El archivo no tiene contenido para previsualizar.');
            }
            if (mime !== 'application/pdf' && !MIMES_ARCHIVO_PERMITIDOS.includes(mime)) {
                throw new Error(`Tipo de archivo no previsualizable (${mime || 'desconocido'}).`);
            }
            const blob = new Blob([bytes], { type: mime });
            const url = URL.createObjectURL(blob);
            liberarVistaPrevia();
            vistaPrevia = {
                url,
                nombre:
                    archivo?.nombre ||
                    documento.archivo_nombre ||
                    documento.nombre_doc ||
                    documento.name ||
                    `Documento ${documento.id}`,
                mime,
                tamano:
                    typeof archivo?.tamano === 'number'
                        ? archivo.tamano
                        : (documento.archivo_tamano ?? null)
            };
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            vistaPreviaCargando = null;
        }
    }

    async function eliminarDocumento(documento: DocumentoFud) {
        if (!docsFud || docGuardando || docEliminando !== null) return;
        const titulo = tituloDocumento(documento);
        if (!confirm(`¿Eliminar el documento “${titulo}” de este FUD? Esta acción no se puede deshacer.`)) {
            return;
        }
        docEliminando = documento.id;
        errorAccionDoc = '';
        const fudId = docsFud.id;
        try {
            try {
                await api('DELETE', `/api/v1/fuds/${fudId}/documentos/${documento.id}`);
            } catch (primero) {
                try {
                    await api('DELETE', `/api/v1/fud-documentos/${documento.id}`);
                } catch {
                    throw primero;
                }
            }
            const estado = await cargarEstadoFud();
            avisarResultadoFud('Documento eliminado', estado);
            await cargarDocumentos();
        } catch (error) {
            errorAccionDoc = String(error);
            app.avisar(errorAccionDoc, 'error');
        } finally {
            docEliminando = null;
        }
    }

    // ------------------------------------------------------------------
    // Pestaña Asesores
    // ------------------------------------------------------------------

    async function cargarAsesores(recargarEstado = true) {
        const solicitud = ++asesSolicitud;
        asesCargando = true;
        asesError = '';
        const parametros = construirParametrosAsesores();
        try {
            const respuesta = await api<{
                total: number;
                pagina: number;
                tamano: number;
                elementos: Asesor[];
            }>('GET', `/api/v1/asesores?${parametros.toString()}`);
            if (solicitud !== asesSolicitud) return;
            const paginasMax = totalPaginas(respuesta.total, TAMANO);
            if (asesPagina > paginasMax && respuesta.total > 0) {
                asesPagina = paginasMax;
                void cargarAsesores();
                return;
            }
            asesores = respuesta.elementos;
            asesTotal = respuesta.total;
            asesListo = true;
            if (recargarEstado) await cargarEstadoFud();
        } catch (error) {
            if (solicitud !== asesSolicitud) return;
            asesError = String(error);
            app.avisar(asesError, 'error');
        } finally {
            if (solicitud === asesSolicitud) asesCargando = false;
        }
    }

    function buscarAses() {
        if (temporizadorAses) {
            clearTimeout(temporizadorAses);
            temporizadorAses = null;
        }
        asesPagina = 1;
        void cargarAsesores();
    }

    function limpiarBusquedaAses() {
        asesBuscar = '';
        buscarAses();
    }

    function cambiarPaginaAses(valor: number) {
        asesPagina = valor;
        void cargarAsesores();
    }

    function abrirNuevoAsesor() {
        editandoAsesorId = null;
        formAsesor = vacioFormAsesor();
        errorFormAsesor = '';
        modalAsesor = true;
    }

    function abrirEdicionAsesor(asesor: Asesor) {
        editandoAsesorId = asesor.id;
        errorFormAsesor = '';
        formAsesor = {
            nombre: asesor.nombre ?? '',
            correo: asesor.correo ?? '',
            telefono: asesor.telefono ?? '',
            sexo:
                asesor.sexo === true || asesor.sexo === 1
                    ? 'true'
                    : asesor.sexo === false || asesor.sexo === 0
                      ? 'false'
                      : '',
            status: esAsesorActivo(asesor.status) ? '1' : '0',
            comentario: asesor.comentario ?? ''
        };
        modalAsesor = true;
    }

    function cerrarModalAsesor() {
        if (guardandoAsesor) return;
        modalAsesor = false;
    }

    async function guardarAsesor() {
        if (guardandoAsesor) return;
        errorFormAsesor = '';
        const nombre = formAsesor.nombre.trim();
        if (!nombre) {
            errorFormAsesor = 'Capture el nombre del asesor.';
            app.avisar(errorFormAsesor, 'error');
            return;
        }
        const cuerpo = {
            nombre,
            correo: formAsesor.correo.trim(),
            telefono: formAsesor.telefono.trim(),
            sexo: formAsesor.sexo === '' ? null : formAsesor.sexo === 'true',
            status: formAsesor.status === '1' ? 1 : 0,
            comentario: formAsesor.comentario.trim()
        };
        guardandoAsesor = true;
        try {
            if (editandoAsesorId !== null) {
                await api('PUT', `/api/v1/asesores/${editandoAsesorId}`, cuerpo);
                const estado = await cargarEstadoFud();
                avisarResultadoFud('Asesor actualizado', estado);
            } else {
                await api('POST', '/api/v1/asesores', cuerpo);
                const estado = await cargarEstadoFud();
                avisarResultadoFud('Asesor creado', estado);
                asesPagina = 1;
            }
            modalAsesor = false;
            await cargarAsesores(false);
        } catch (error) {
            errorFormAsesor = String(error);
            app.avisar(errorFormAsesor, 'error');
        } finally {
            guardandoAsesor = false;
        }
    }

    async function desactivarAsesor(asesor: Asesor) {
        const nombre = asesor.nombre || `#${asesor.id}`;
        if (
            !confirm(
                `¿Desactivar al asesor ${nombre}? No se eliminará; dejará de estar disponible para nuevas designaciones.`
            )
        ) {
            return;
        }
        asesAccionandoId = asesor.id;
        try {
            await api('DELETE', `/api/v1/asesores/${asesor.id}`);
            const estado = await cargarEstadoFud();
            avisarResultadoFud('Asesor desactivado', estado);
            await cargarAsesores(false);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            asesAccionandoId = null;
        }
    }

    async function cargarAsesoresActivos() {
        asesoresActivosCargando = true;
        asesoresActivosError = '';
        try {
            const encontrados: Asesor[] = [];
            let paginaActual = 1;
            let total = 0;
            for (let intento = 0; intento < 20; intento += 1) {
                const respuesta = await api<{ total: number; elementos: Asesor[] }>(
                    'GET',
                    `/api/v1/asesores?pagina=${paginaActual}&tamano=100`
                );
                total = respuesta.total;
                encontrados.push(...respuesta.elementos);
                if (encontrados.length >= total || respuesta.elementos.length === 0) break;
                paginaActual += 1;
            }
            asesoresActivos = encontrados.filter((asesor) => esAsesorActivo(asesor.status));
        } catch (error) {
            asesoresActivosError = String(error);
            app.avisar(asesoresActivosError, 'error');
        } finally {
            asesoresActivosCargando = false;
        }
    }

    // ------------------------------------------------------------------
    // Pestaña Historial De Ayudas
    // ------------------------------------------------------------------

    function construirParametrosHist(): URLSearchParams {
        const parametros = new URLSearchParams();
        const buscar = histBuscar.trim();
        if (buscar) parametros.set('buscar', buscar);
        parametros.set('pagina', String(histPagina));
        parametros.set('tamano', String(TAMANO));
        return parametros;
    }

    async function cargarHistorial() {
        const solicitud = ++histSolicitud;
        histCargando = true;
        histError = '';
        try {
            const respuesta = await api<{
                total: number;
                pagina: number;
                tamano: number;
                elementos: HistoAyuda[];
            }>('GET', `/api/v1/histo-ayudas?${construirParametrosHist().toString()}`);
            if (solicitud !== histSolicitud) return;
            const paginasMax = totalPaginas(respuesta.total, TAMANO);
            if (histPagina > paginasMax && respuesta.total > 0) {
                histPagina = paginasMax;
                void cargarHistorial();
                return;
            }
            histoAyudas = respuesta.elementos;
            histTotal = respuesta.total;
            histListo = true;
        } catch (error) {
            if (solicitud !== histSolicitud) return;
            histError = String(error);
            app.avisar(histError, 'error');
        } finally {
            if (solicitud === histSolicitud) histCargando = false;
        }
    }

    function buscarHist() {
        if (temporizadorHist) {
            clearTimeout(temporizadorHist);
            temporizadorHist = null;
        }
        histPagina = 1;
        void cargarHistorial();
    }

    function limpiarBusquedaHist() {
        histBuscar = '';
        buscarHist();
    }

    function cambiarPaginaHist(valor: number) {
        histPagina = valor;
        void cargarHistorial();
    }

    async function cargarOpcionesHist() {
        if (opcionesHistCargando || opcionesHist.ayudas.length > 0) return;
        opcionesHistCargando = true;
        try {
            const respuesta = await api<OpcionesHist>('GET', '/api/v1/histo-ayudas/opciones');
            opcionesHist = {
                delegaciones:
                    respuesta.delegaciones?.length > 0
                        ? respuesta.delegaciones
                        : DELEGACIONES_HIST,
                ayudas: respuesta.ayudas ?? []
            };
        } catch (error) {
            opcionesHist = { delegaciones: DELEGACIONES_HIST, ayudas: opcionesHist.ayudas };
            app.avisar(String(error), 'error');
        } finally {
            opcionesHistCargando = false;
        }
    }

    function programarBusquedaFudHist() {
        if (temporizadorFudHist) clearTimeout(temporizadorFudHist);
        temporizadorFudHist = setTimeout(() => {
            temporizadorFudHist = null;
            void buscarFudsHist();
        }, 300);
    }

    async function buscarFudsHist() {
        const texto = histFudBuscar.trim();
        if (!texto) {
            histFudResultados = [];
            return;
        }
        histFudBuscando = true;
        try {
            const respuesta = await api<{ elementos: FudOpcionHist[] }>(
                'GET',
                `/api/v1/histo-ayudas/fuds?buscar=${encodeURIComponent(texto)}`
            );
            histFudResultados = respuesta.elementos ?? [];
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            histFudBuscando = false;
        }
    }

    function normalizarSexoHist(valor: unknown): string {
        const clave = String(valor ?? '')
            .trim()
            .toLowerCase();
        if (!clave) return '';
        if (clave === 'hombre' || clave === 'masculino' || clave === 'h') return 'HOMBRE';
        if (clave === 'mujer' || clave === 'femenino' || clave === 'f' || clave === 'm') {
            return 'MUJER';
        }
        return clave.toUpperCase();
    }

    function normalizarTipoVictimaHist(valor: unknown): string {
        const texto = String(valor ?? '').trim();
        const clave = texto.toLowerCase();
        if (clave === '1' || clave.includes('directa')) return 'VÍCTIMA DIRECTA';
        if (clave === '2' || clave.includes('indirecta')) return 'VÍCTIMA INDIRECTA';
        return texto;
    }

    function seleccionarFudHist(fud: FudOpcionHist) {
        formHist.fud_id = String(fud.id);
        const nombre =
            fud.nombre_completo ||
            [fud.nombre_victima, fud.apellido1_victima, fud.apellido2_victima]
                .filter(Boolean)
                .join(' ')
                .trim();
        formHist.nombre = nombre;
        formHist.nombre_victima = nombre;
        formHist.sexo = normalizarSexoHist(fud.sexo_victima);
        formHist.edad =
            fud.edad_victima !== null && fud.edad_victima !== undefined
                ? String(fud.edad_victima)
                : '';
        formHist.municipio = String(
            fud.municipio_victima ?? fud.municipio_hechos ?? fud.municipio ?? ''
        ).trim();
        formHist.tipo_victima = normalizarTipoVictimaHist(fud.tipovictima);
        histFudBuscar = [fud.unico, nombre].filter(Boolean).join(' — ');
        histFudResultados = [];
    }

    function abrirNuevoHist() {
        editandoHistId = null;
        formHist = vacioFormHist();
        errorFormHist = '';
        histFudBuscar = '';
        histFudResultados = [];
        modalHist = true;
        void cargarOpcionesHist();
    }

    function abrirEdicionHist(fila: HistoAyuda) {
        editandoHistId = fila.id;
        errorFormHist = '';
        const texto = (valor: unknown): string =>
            valor === null || valor === undefined ? '' : String(valor);
        formHist = {
            delegacion: texto(fila.delegacion),
            fecha: texto(fila.fecha).slice(0, 10),
            fud_id: texto(fila.fud_id),
            tipo_ayuda: texto(fila.tipo_ayuda),
            ambito: texto(fila.ambito),
            nombre: texto(fila.nombre),
            parentesco: texto(fila.parentesco),
            costo: texto(fila.costo),
            comentario: texto(fila.comentario),
            observaciones: texto(fila.observaciones),
            folio: fila.folio !== null && fila.folio !== undefined && Number(fila.folio) > 0
                ? texto(fila.folio)
                : '',
            no_expediente_ts: texto(fila.no_expediente_ts),
            nombre_iniciales: texto(fila.nombre_iniciales),
            nombre_victima: texto(fila.nombre_victima),
            sexo: texto(fila.sexo),
            edad: texto(fila.edad),
            delito: texto(fila.delito),
            municipio: texto(fila.municipio),
            tipo_victima: texto(fila.tipo_victima),
            modalidad: texto(fila.modalidad),
            psicologa: texto(fila.psicologa)
        };
        histFudBuscar = [fila.fud_unico, fila.victima_nombre].filter(Boolean).join(' — ');
        histFudResultados = [];
        modalHist = true;
        void cargarOpcionesHist();
    }

    function cerrarModalHist() {
        if (guardandoHist) return;
        modalHist = false;
    }

    function cuerpoHist(): Record<string, unknown> {
        const esMental = formHist.tipo_ayuda === 'MENTAL';
        const numero = (valor: string): number | null => {
            const texto = valor.trim();
            if (!texto) return null;
            const parseado = Number(texto);
            return Number.isFinite(parseado) ? parseado : null;
        };
        const textoONulo = (valor: string): string | null => valor.trim() || null;
        return {
            fud_id: formHist.fud_id ? Number(formHist.fud_id) : null,
            fecha: formHist.fecha,
            tipo_ayuda: formHist.tipo_ayuda,
            delegacion: formHist.delegacion,
            ambito: formHist.ambito,
            costo: numero(formHist.costo) ?? 0,
            nombre: textoONulo(formHist.nombre),
            parentesco: textoONulo(formHist.parentesco),
            comentario: textoONulo(formHist.comentario),
            observaciones: textoONulo(formHist.observaciones),
            folio: esMental ? (numero(formHist.folio) ?? 0) : 0,
            no_expediente_ts: esMental ? textoONulo(formHist.no_expediente_ts) : null,
            nombre_iniciales: esMental ? textoONulo(formHist.nombre_iniciales) : null,
            nombre_victima: esMental ? textoONulo(formHist.nombre_victima) : null,
            sexo: esMental ? textoONulo(formHist.sexo) : null,
            edad: esMental ? numero(formHist.edad) : null,
            delito: esMental ? textoONulo(formHist.delito) : null,
            municipio: esMental ? textoONulo(formHist.municipio) : null,
            tipo_victima: esMental ? textoONulo(formHist.tipo_victima) : null,
            modalidad: esMental ? textoONulo(formHist.modalidad) : null,
            psicologa: esMental ? textoONulo(formHist.psicologa) : null
        };
    }

    async function guardarHist() {
        if (guardandoHist) return;
        errorFormHist = '';
        const requeridos: [string, string][] = [
            ['delegacion', 'la delegación'],
            ['fecha', 'la fecha'],
            ['fud_id', 'el expediente'],
            ['tipo_ayuda', 'el tipo de ayuda'],
            ['ambito', 'el ámbito']
        ];
        const faltante = requeridos.find(([campo]) => !formHist[campo as keyof FormHistoAyuda].trim());
        if (faltante) {
            errorFormHist = `Seleccione ${faltante[1]}.`;
            app.avisar(errorFormHist, 'error');
            return;
        }
        if (formHist.costo.trim() && Number(formHist.costo) < 0) {
            errorFormHist = 'El costo no puede ser negativo.';
            app.avisar(errorFormHist, 'error');
            return;
        }
        if (formHist.tipo_ayuda === 'MENTAL' && formHist.edad.trim()) {
            const edad = Number(formHist.edad);
            if (!Number.isInteger(edad) || edad < 0 || edad > 130) {
                errorFormHist = 'La edad debe ser un número entero entre 0 y 130.';
                app.avisar(errorFormHist, 'error');
                return;
            }
        }
        guardandoHist = true;
        try {
            if (editandoHistId !== null) {
                await api('PUT', `/api/v1/histo-ayudas/${editandoHistId}`, cuerpoHist());
                app.avisar('Ayuda actualizada');
            } else {
                await api('POST', '/api/v1/histo-ayudas', cuerpoHist());
                app.avisar('Ayuda registrada');
                histPagina = 1;
            }
            modalHist = false;
            await cargarHistorial();
        } catch (error) {
            errorFormHist = String(error);
            app.avisar(errorFormHist, 'error');
        } finally {
            guardandoHist = false;
        }
    }

    async function eliminarHist(fila: HistoAyuda) {
        const referencia = fila.fud_unico || `#${fila.id}`;
        if (!confirm(`¿Eliminar la ayuda del expediente ${referencia}? Dejará de mostrarse en el historial.`)) {
            return;
        }
        histAccionandoId = fila.id;
        try {
            await api('DELETE', `/api/v1/histo-ayudas/${fila.id}`);
            app.avisar('Ayuda eliminada');
            await cargarHistorial();
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            histAccionandoId = null;
        }
    }

    async function generarReciboHist(id: number) {
        if (generandoReciboHistId !== null) return;
        generandoReciboHistId = id;
        try {
            const respuesta = await api<{ ok: boolean; nombre: string; ruta: string }>(
                'POST',
                `/api/v1/histo-ayudas/${id}/recibo`,
                {}
            );
            if (!respuesta.ruta) return;
            app.avisar(`Recibo guardado en ${respuesta.ruta}`);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            generandoReciboHistId = null;
        }
    }

    // ------------------------------------------------------------------
    // Pestaña Designaciones: listado
    // ------------------------------------------------------------------

    async function cargarDesignaciones(recargarEstado = true) {
        const solicitud = ++desSolicitud;
        desCargando = true;
        desError = '';
        const parametros = construirParametrosDesignaciones();
        try {
            const respuesta = await api<{
                total: number;
                pagina: number;
                tamano: number;
                elementos: Record<string, unknown>[];
            }>('GET', `/api/v1/designaciones?${parametros.toString()}`);
            if (solicitud !== desSolicitud) return;
            const paginasMax = totalPaginas(respuesta.total, TAMANO);
            if (desPagina > paginasMax && respuesta.total > 0) {
                desPagina = paginasMax;
                void cargarDesignaciones();
                return;
            }
            designaciones = respuesta.elementos.map(normalizarFilaDesignacion);
            desTotal = respuesta.total;
            desListo = true;
            if (recargarEstado) await cargarEstadoFud();
        } catch (error) {
            if (solicitud !== desSolicitud) return;
            desError = String(error);
            app.avisar(desError, 'error');
        } finally {
            if (solicitud === desSolicitud) desCargando = false;
        }
    }

    function buscarDes() {
        if (temporizadorDes) {
            clearTimeout(temporizadorDes);
            temporizadorDes = null;
        }
        desPagina = 1;
        void cargarDesignaciones();
    }

    function limpiarFiltrosDes() {
        desBuscar = '';
        desFiltroFudId = '';
        buscarDes();
    }

    function cambiarPaginaDes(valor: number) {
        desPagina = valor;
        void cargarDesignaciones();
    }

    async function desactivarDesignacion(fila: FilaDesignacion) {
        const etiqueta = fila.unico || `#${fila.id}`;
        if (
            !confirm(
                `¿Desactivar la designación del FUD ${etiqueta}? No se eliminará del historial; dejará de estar activa.`
            )
        ) {
            return;
        }
        desAccionandoId = fila.id;
        try {
            await api('DELETE', `/api/v1/designaciones/${fila.id}`);
            const estado = await cargarEstadoFud();
            avisarResultadoFud('Designación desactivada', estado);
            await cargarDesignaciones(false);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            desAccionandoId = null;
        }
    }

    async function generarWordDesignacion(id: number) {
        if (generandoWordDesId !== null) return;
        generandoWordDesId = id;
        try {
            const respuesta = await api<{ ok: boolean; nombre: string; ruta: string }>(
                'POST',
                `/api/v1/designaciones/${id}/word`,
                {}
            );
            if (!respuesta.ruta) return;
            app.avisar(`Formato Word guardado en ${respuesta.ruta}`);
            await cargarEstadoFud();
            await cargarDesignaciones(false);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            generandoWordDesId = null;
        }
    }

    function tituloDocumentoRegistroOficialia(valor: string): string {
        const limpio = valor.trim();
        return /^reg\b/i.test(limpio) ? `reg${limpio.slice(3)}` : `reg ${limpio}`;
    }

    function decodificarBase64(contenido: string): Uint8Array<ArrayBuffer> {
        const binario = atob(contenido);
        const bytes = new Uint8Array(new ArrayBuffer(binario.length));
        for (let indice = 0; indice < binario.length; indice += 1) {
            bytes[indice] = binario.charCodeAt(indice);
        }
        return bytes;
    }

    async function abrirRegistroOficialia(fila: FilaDesignacion) {
        if (abriendoRegistroOficialiaId !== null) return;
        const valor = (fila.reg_oficialia ?? '').trim();
        if (!valor) {
            app.avisar('La designación no tiene Registro de oficialía.', 'error');
            return;
        }
        const titulo = tituloDocumentoRegistroOficialia(valor);
        abriendoRegistroOficialiaId = fila.id;
        try {
            const respuesta = await apiServidor<{
                documento_id?: number;
                titulo?: string;
                nombre?: string;
                mime?: string;
                tamano?: number;
                contenido_base64?: string;
            }>(
                'GET',
                `/api/v1/integraciones/paperless/documento?titulo=${encodeURIComponent(titulo)}`
            );
            const mime = String(respuesta.mime || '')
                .trim()
                .toLowerCase();
            if (!respuesta.contenido_base64) {
                throw new Error('Paperless-ngx no devolvió el documento.');
            }
            if (mime !== 'application/pdf' && !MIMES_ARCHIVO_PERMITIDOS.includes(mime)) {
                throw new Error(`Tipo de archivo no previsualizable (${mime || 'desconocido'}).`);
            }
            const bytes = decodificarBase64(respuesta.contenido_base64);
            if (bytes.length === 0) {
                throw new Error('El documento de Paperless-ngx está vacío.');
            }
            const url = URL.createObjectURL(new Blob([bytes], { type: mime }));
            liberarVistaPrevia();
            vistaPrevia = {
                url,
                nombre: respuesta.titulo || respuesta.nombre || titulo,
                mime,
                tamano: typeof respuesta.tamano === 'number' ? respuesta.tamano : bytes.length
            };
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            abriendoRegistroOficialiaId = null;
        }
    }

    async function exportarDesignaciones() {
        if (exportandoDes) return;
        exportandoDes = true;
        try {
            const parametros = construirParametrosDesignaciones();
            parametros.delete('pagina');
            parametros.delete('tamano');
            const consulta = parametros.toString();
            const respuesta = await api<{ ok: boolean; nombre: string; ruta: string }>(
                'GET',
                `/api/v1/designaciones/exportar${consulta ? `?${consulta}` : ''}`
            );
            if (!respuesta.ruta) return;
            app.avisar(`Excel guardado en ${respuesta.ruta}`);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            exportandoDes = false;
        }
    }

    async function exportarRegistros() {
        if (exportandoReg) return;
        exportandoReg = true;
        try {
            const parametros = construirParametrosRegistros();
            parametros.delete('pagina');
            parametros.delete('tamano');
            const consulta = parametros.toString();
            const respuesta = await api<{ ok: boolean; nombre: string; ruta: string }>(
                'GET',
                `/api/v1/registros/exportar${consulta ? `?${consulta}` : ''}`
            );
            if (!respuesta.ruta) return;
            app.avisar(`Excel guardado en ${respuesta.ruta}`);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            exportandoReg = false;
        }
    }

    // ------------------------------------------------------------------
    // Pestaña Designaciones: modal de alta y edición
    // ------------------------------------------------------------------

    function valorAsesorPayload(valor: string): unknown {
        if (!valor) return null;
        const encontrado = asesoresActivos.find(
            (asesor) => String(asesor.tempid ?? '') === valor
        );
        if (encontrado && encontrado.tempid !== null && encontrado.tempid !== undefined) {
            return encontrado.tempid;
        }
        if (detalleAsesorRaw !== null && String(detalleAsesorRaw) === valor) {
            return detalleAsesorRaw;
        }
        return valor;
    }

    function aplicarDetalleDesignacion(detalle: Record<string, unknown>) {
        const asesorId = detalle.asesor_id;
        formDes = {
            fud_id: textoValor(detalle.fud_id),
            crear_expediente: '',
            numero_expediente: '',
            asesor_id: textoValor(asesorId),
            asunto: textoValor(detalle.asunto),
            fecha: valorFecha(detalle.fecha),
            reg_oficialia: textoValor(detalle.reg_oficialia),
            fecha_recepcion_saj: valorFecha(detalle.fecha_recepcion_saj),
            fecha_oficio: textoValor(detalle.fecha_oficio),
            num_oficio_autoridad: textoValor(detalle.num_oficio_autoridad),
            num_oficio_saj: textoValor(detalle.num_oficio_saj),
            inst_dirige: textoValor(detalle.inst_dirige),
            cdi_nuat_cja_toca: textoValor(detalle.cdi_nuat_cja_toca),
            municipio: textoValor(detalle.municipio),
            victima: textoValor(detalle.victima),
            autoridad_respuesta: textoValor(detalle.autoridad_respuesta),
            firmado_por: textoValor(detalle.firmado_por),
            observacion: textoValor(detalle.observacion)
        };
        if (typeof asesorId === 'string' || typeof asesorId === 'number') {
            detalleAsesorRaw = asesorId;
        }
        const nombreAsesor = textoValor(detalle.asesor) || textoValor(detalle.asesor_nombre);
        if (nombreAsesor) asesorNombreEdicion = nombreAsesor;
    }

    async function cargarDetalleDesignacion(id: number) {
        const solicitud = ++detalleDesSolicitud;
        cargandoDetalleDes = true;
        errorCargaDes = '';
        try {
            const detalle = await api<Record<string, unknown>>(
                'GET',
                `/api/v1/designaciones/${id}`
            );
            if (solicitud !== detalleDesSolicitud) return;
            aplicarDetalleDesignacion(detalle);
            void cargarEstadoFud();
        } catch (error) {
            if (solicitud !== detalleDesSolicitud) return;
            errorCargaDes = String(error);
            app.avisar(errorCargaDes, 'error');
        } finally {
            if (solicitud === detalleDesSolicitud) cargandoDetalleDes = false;
        }
    }

    async function abrirNuevaDesignacion() {
        editandoDesId = null;
        errorFormDes = '';
        errorCargaDes = '';
        cargandoDetalleDes = false;
        detalleAsesorRaw = null;
        asesorNombreEdicion = '';
        formDes = vacioFormDesignacion();
        const hoy = fechaHoy();
        formDes.fecha = hoy;
        formDes.fecha_recepcion_saj = hoy;
        formDes.autoridad_respuesta = 'SUBDIRECTORA DE ASESORÍA JURÍDICA';
        formDes.firmado_por = 'SILVIA OLVERA DÍAZ';
        modalDes = true;
        void cargarEstadoFud();
        await cargarAsesoresActivos();
    }

    async function abrirEdicionDesignacion(fila: FilaDesignacion) {
        editandoDesId = fila.id;
        errorFormDes = '';
        errorCargaDes = '';
        formDes = vacioFormDesignacion();
        asesorNombreEdicion = fila.asesor ?? '';
        detalleAsesorRaw = fila.asesor_id ?? null;
        modalDes = true;
        await Promise.allSettled([
            cargarAsesoresActivos(),
            cargarDetalleDesignacion(fila.id)
        ]);
    }

    function reintentarDetalleDesignacion() {
        if (editandoDesId !== null) void cargarDetalleDesignacion(editandoDesId);
    }

    function cerrarModalDes() {
        if (guardandoDes) return;
        modalDes = false;
    }

    function construirCuerpoDesignacion():
        | { cuerpo: Record<string, unknown> }
        | { error: string } {
        if (!formDes.asesor_id) {
            return { error: 'Seleccione el asesor asignado.' };
        }
        const cuerpo: Record<string, unknown> = {
            asesor_id: valorAsesorPayload(formDes.asesor_id)
        };
        const usaExpedienteExistente =
            formDes.asunto === 'RA' && formDes.crear_expediente === 'existente';
        if (editandoDesId !== null) {
            const fudTexto = formDes.fud_id.trim();
            const fudNumero = Number(fudTexto);
            if (!fudTexto || !Number.isInteger(fudNumero) || fudNumero <= 0) {
                return { error: 'Capture un ID de FUD numérico válido.' };
            }
            cuerpo.fud_id = fudNumero;
        } else if (formDes.asunto === 'RA' && !formDes.crear_expediente) {
            return { error: 'Indique si la RA creará un nuevo expediente o usará uno existente.' };
        } else if (usaExpedienteExistente) {
            const numero = formDes.numero_expediente.trim();
            if (!numero) {
                return { error: 'Capture el número de expediente para la RA.' };
            }
            cuerpo.numero_expediente = numero;
        } else {
            if (!formDes.victima.trim()) {
                return { error: 'Capture el nombre de la víctima para crear el expediente.' };
            }
            if (!formDes.cdi_nuat_cja_toca.trim()) {
                return { error: 'Capture CDI / NUAT / CJA / TOCA para validar el expediente.' };
            }
        }
        for (const clave of CAMPOS_DES_TEXTO) {
            cuerpo[clave] = formDes[clave].trim();
        }
        if (formDes.asunto) cuerpo.asunto = formDes.asunto;
        if (formDes.fecha) cuerpo.fecha = formDes.fecha;
        if (formDes.fecha_recepcion_saj) cuerpo.fecha_recepcion_saj = formDes.fecha_recepcion_saj;
        return { cuerpo };
    }

    async function guardarDesignacion() {
        if (guardandoDes) return;
        errorFormDes = '';
        const resultado = construirCuerpoDesignacion();
        if ('error' in resultado) {
            errorFormDes = resultado.error;
            app.avisar(errorFormDes, 'error');
            return;
        }
        guardandoDes = true;
        try {
            if (editandoDesId !== null) {
                await api('PUT', `/api/v1/designaciones/${editandoDesId}`, resultado.cuerpo);
                const estado = await cargarEstadoFud();
                avisarResultadoFud('Designación actualizada', estado);
            } else {
                await api('POST', '/api/v1/designaciones', resultado.cuerpo);
                const estado = await cargarEstadoFud();
                avisarResultadoFud('Designación creada', estado);
                desPagina = 1;
            }
            modalDes = false;
            await cargarDesignaciones(false);
        } catch (error) {
            errorFormDes = String(error);
            app.avisar(errorFormDes, 'error');
        } finally {
            guardandoDes = false;
        }
    }

    // ------------------------------------------------------------------
    // Pestaña Registro: listado
    // ------------------------------------------------------------------

    function valorRegistro(valor: unknown): ValorRegistro {
        if (valor === null || valor === undefined) return null;
        if (typeof valor === 'string') {
            const texto = valor.trim();
            return texto || null;
        }
        if (typeof valor === 'number') return Number.isFinite(valor) ? valor : null;
        if (typeof valor === 'boolean') return valor ? 1 : 0;
        return String(valor);
    }

    function normalizarFilaRegistro(crudo: Record<string, unknown>): FilaRegistro {
        const idDb = Number(crudo.id_db);
        const fila = {
            id_db: Number.isFinite(idDb) ? idDb : 0
        } as unknown as FilaRegistro;
        for (const clave of CAMPOS_FILA_REGISTRO) {
            fila[clave] = valorRegistro(crudo[clave]);
        }
        return fila;
    }

    function formatearRegistroReg(fila: FilaRegistro): string {
        const registro = fila.REGISTRO;
        if (registro === null || registro === undefined) return '—';
        const textoRegistro = String(registro).trim();
        if (!textoRegistro || textoRegistro === '0') return '—';
        const base = textoRegistro.padStart(5, '0');
        const dregistro = textoValor(fila.DREGISTRO).trim();
        return dregistro ? `${base}/${dregistro}` : base;
    }

    function formatearRegistroFud(fila: FilaFud): string {
        const registro = (fila.registro ?? '').trim();
        if (!registro || registro === '0') return '—';
        const base = registro.padStart(5, '0');
        const clave = (fila.registro_clave ?? '').trim();
        return clave ? `${base}/${clave}` : base;
    }

    function formatearTipoVictima(valor: ValorRegistro): string {
        const texto = textoValor(valor).trim();
        if (!texto) return '—';
        const etiquetas: Record<string, string> = {
            '1': 'Víctima Directa',
            '2': 'Víctima Indirecta',
            '3': 'Víctima Potencial'
        };
        return etiquetas[texto] ?? texto;
    }

    function etiquetaRegistroReg(fila: FilaRegistro): string {
        const registro = formatearRegistroReg(fila);
        return registro !== '—' ? registro : `#${fila.id_db}`;
    }

    function valorColumnaReg(fila: FilaRegistro, clave: ClaveColumnaReg): string {
        if (clave === 'registro') return formatearRegistroReg(fila);
        if (clave === 'tipodevictima') return formatearTipoVictima(fila.tipodevictima);
        const texto = textoValor(fila[clave]).trim();
        return texto || '—';
    }

    async function cargarResumenRegistros() {
        const solicitud = ++resumenRegSolicitud;
        resumenRegCargando = true;
        resumenRegError = '';
        try {
            const respuesta = await api<{
                anio: number;
                mes: number;
                elementos: { clave: string; titulo: string; valor: number; meta: number }[];
            }>('GET', '/api/v1/registros/resumen');
            if (solicitud !== resumenRegSolicitud) return;
            resumenReg = respuesta;
        } catch (error) {
            if (solicitud !== resumenRegSolicitud) return;
            resumenReg = null;
            resumenRegError = String(error);
        } finally {
            if (solicitud === resumenRegSolicitud) resumenRegCargando = false;
        }
    }

    async function cargarRegistros(recargarEstado = true) {
        const solicitud = ++regSolicitud;
        regCargando = true;
        regError = '';
        void cargarResumenRegistros();
        const parametros = construirParametrosRegistros();
        try {
            const respuesta = await api<{
                total: number;
                pagina: number;
                tamano: number;
                elementos: Record<string, unknown>[];
            }>('GET', `/api/v1/registros?${parametros.toString()}`);
            if (solicitud !== regSolicitud) return;
            const paginasMax = totalPaginas(respuesta.total, TAMANO);
            if (regPagina > paginasMax && respuesta.total > 0) {
                regPagina = paginasMax;
                void cargarRegistros();
                return;
            }
            registros = (respuesta.elementos ?? []).map(normalizarFilaRegistro);
            regTotal = respuesta.total;
            regListo = true;
            if (recargarEstado) await cargarEstadoFud();
        } catch (error) {
            if (solicitud !== regSolicitud) return;
            regError = String(error);
            app.avisar(regError, 'error');
        } finally {
            if (solicitud === regSolicitud) regCargando = false;
        }
    }

    function buscarReg() {
        if (temporizadorReg) {
            clearTimeout(temporizadorReg);
            temporizadorReg = null;
        }
        guardarFiltros(CLAVE_FILTROS_REG, filtrosReg);
        guardarFiltros(CLAVE_FILTROS_REG_COLUMNAS, filtrosColumnasReg);
        regPagina = 1;
        void cargarRegistros();
    }

    function limpiarBusquedaReg() {
        filtrosReg = { ...filtrosReg, buscar: '' };
        buscarReg();
    }

    function cambiarPaginaReg(valor: number) {
        regPagina = valor;
        void cargarRegistros();
    }

    async function eliminarRegistro(fila: FilaRegistro) {
        const etiqueta = etiquetaRegistroReg(fila);
        if (!confirm(`¿Eliminar el registro ${etiqueta}? Esta acción no se puede deshacer.`)) {
            return;
        }
        regAccionandoId = fila.id_db;
        try {
            await api('DELETE', `/api/v1/registros/${fila.id_db}`);
            const estado = await cargarEstadoFud();
            avisarResultadoFud('Registro eliminado', estado);
            await cargarRegistros(false);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            regAccionandoId = null;
        }
    }

    // ------------------------------------------------------------------
    // Pestaña Registro: modal de alta y edición
    // ------------------------------------------------------------------

    function vacioFormRegistro(): Record<CampoRegistro, string> {
        const form = Object.fromEntries(
            DEFINICIONES_REGISTRO.map((campo) => [campo.clave, ''])
        ) as Record<CampoRegistro, string>;
        for (const clave of CAMPOS_REGISTRO_DEFECTO_CERO) form[clave] = '0';
        return form;
    }

    function valorFechaRegistro(valor: unknown): string {
        const texto = textoValor(valor).trim();
        if (!texto) return '';
        const iso = /^(\d{4}-\d{2}-\d{2})/.exec(texto);
        if (iso) return iso[1];
        const dmy = /^(\d{1,2})\/(\d{1,2})\/(\d{4})$/.exec(texto);
        if (dmy) return `${dmy[3]}-${dmy[2].padStart(2, '0')}-${dmy[1].padStart(2, '0')}`;
        return '';
    }

    function idFudRegistro(): number | null {
        const texto = formReg.id.trim();
        if (!/^\d+$/.test(texto)) return null;
        const numero = Number(texto);
        return Number.isSafeInteger(numero) && numero > 0 ? numero : null;
    }

    function aplicarDetalleRegistro(detalle: Record<string, unknown>) {
        const siguiente = vacioFormRegistro();
        for (const campo of DEFINICIONES_REGISTRO) {
            const valor = detalle[campo.clave];
            siguiente[campo.clave] =
                campo.clave === 'FECHAREGISTRO' ? valorFechaRegistro(valor) : textoValor(valor);
        }
        formReg = siguiente;

        const crudos = Array.isArray(detalle.seguimientos) ? detalle.seguimientos : [];
        seguimientosReg = crudos.map((item, indice) => {
            const registro =
                item && typeof item === 'object' ? (item as Record<string, unknown>) : {};
            const idCrudo = Number(registro.id);
            const adscripCrudo = registro.adscrip;
            const adscripNumero = Number(adscripCrudo);
            const tieneAdscrip =
                adscripCrudo !== null &&
                adscripCrudo !== undefined &&
                String(adscripCrudo).trim() !== '' &&
                Number.isFinite(adscripNumero);
            return {
                id: Number.isFinite(idCrudo) ? idCrudo : indice,
                fecha: textoValor(registro.fecha).trim() || null,
                tipo: textoValor(registro.tipo).trim() || null,
                comentario: textoValor(registro.comentario).trim() || null,
                adscrip: tieneAdscrip ? adscripNumero : null,
                usuario_nombre: textoValor(registro.usuario_nombre).trim() || null
            };
        });
    }

    async function cargarDetalleRegistro(id: number) {
        const solicitud = ++detalleRegSolicitud;
        cargandoDetalleReg = true;
        errorCargaReg = '';
        try {
            const detalle = await api<Record<string, unknown>>(
                'GET',
                `/api/v1/registros/${id}`
            );
            if (solicitud !== detalleRegSolicitud) return;
            aplicarDetalleRegistro(detalle);
            void cargarEstadoFud();
        } catch (error) {
            if (solicitud !== detalleRegSolicitud) return;
            errorCargaReg = String(error);
            app.avisar(errorCargaReg, 'error');
        } finally {
            if (solicitud === detalleRegSolicitud) cargandoDetalleReg = false;
        }
    }

    function reintentarDetalleRegistro() {
        if (editandoRegId !== null) void cargarDetalleRegistro(editandoRegId);
    }

    function invalidarDetalleRegistro() {
        detalleRegSolicitud += 1;
        cargandoDetalleReg = false;
    }

    async function abrirEdicionRegistro(fila: FilaRegistro) {
        editandoRegId = fila.id_db;
        errorFormularioReg = '';
        errorCargaReg = '';
        seguimientosReg = [];
        seccionReg = 'solicitante';
        documentosRegistroSolicitud += 1;
        documentosRegistro = [];
        documentosRegistroError = '';
        documentosRegistroCargando = false;
        formReg = vacioFormRegistro();
        modalReg = true;
        await cargarDetalleRegistro(fila.id_db);
    }

    function cerrarModalReg() {
        if (guardandoReg || generandoReg) return;
        invalidarDetalleRegistro();
        documentosRegistroSolicitud += 1;
        documentosRegistro = [];
        documentosRegistroError = '';
        documentosRegistroCargando = false;
        modalReg = false;
    }

    function seleccionarSeccionReg(id: SeccionRegId) {
        seccionReg = id;
        if (
            id === 'documentos' &&
            editandoRegId !== null &&
            app.permiso('fud_documentos:leer')
        ) {
            void cargarDocumentosRegistro();
        }
    }

    function abrirFudDesdeRegistro() {
        const id = idFudRegistro();
        if (id === null) return;
        modalReg = false;
        pestanaActiva = 'fuds';
        menuColumnas = null;
        filtrosAbiertos = null;
        void abrirEdicionFud({ id });
    }

    function construirCuerpoRegistro():
        | { cuerpo: Record<string, unknown> }
        | { error: string } {
        const faltantes: string[] = [];
        for (const clave of CAMPOS_REGISTRO_REQUERIDOS) {
            if (!formReg[clave].trim()) faltantes.push(ETIQUETAS_REGISTRO[clave]);
        }
        if (faltantes.length > 0) {
            return { error: `Complete los campos obligatorios: ${faltantes.join(', ')}.` };
        }

        const esAdmin = app.esAdministrador();
        const cuerpo: Record<string, unknown> = {};
        const invalidos: string[] = [];
        for (const campo of DEFINICIONES_REGISTRO) {
            const clave = campo.clave;
            if (campo.soloAdmin && !esAdmin) continue;
            const texto = formReg[clave].trim();
            if (CAMPOS_REGISTRO_NUMERICOS.includes(clave)) {
                if (!texto) {
                    cuerpo[clave] = null;
                    continue;
                }
                const numero = Number(texto);
                if (!/^\d+$/.test(texto) || !Number.isSafeInteger(numero)) {
                    invalidos.push(campo.etiqueta);
                    continue;
                }
                if (clave === 'EDAD' && numero > 150) {
                    return { error: 'La edad debe ser un número entero entre 0 y 150 años.' };
                }
                cuerpo[clave] = numero;
            } else {
                cuerpo[clave] = texto || null;
            }
        }
        if (invalidos.length > 0) {
            return { error: `Capture números enteros válidos en: ${invalidos.join(', ')}.` };
        }
        return { cuerpo };
    }

    async function guardarRegistro() {
        if (guardandoReg) return;
        errorFormularioReg = '';
        const resultado = construirCuerpoRegistro();
        if ('error' in resultado) {
            errorFormularioReg = resultado.error;
            app.avisar(errorFormularioReg, 'error');
            return;
        }
        const eraEdicion = editandoRegId !== null;
        guardandoReg = true;
        try {
            if (editandoRegId !== null) {
                await api('PUT', `/api/v1/registros/${editandoRegId}`, resultado.cuerpo);
            } else {
                await api('POST', '/api/v1/registros', resultado.cuerpo);
            }
            modalReg = false;
            if (!eraEdicion) regPagina = 1;
            const estado = await cargarEstadoFud();
            avisarResultadoFud(eraEdicion ? 'Registro actualizado' : 'Registro creado', estado);
            await cargarRegistros(false);
        } catch (error) {
            errorFormularioReg = String(error);
            app.avisar(errorFormularioReg, 'error');
        } finally {
            guardandoReg = false;
        }
    }

    async function generarRegistro() {
        if (!editandoRegId || generandoReg || guardandoReg) return;
        errorFormularioReg = '';
        generandoReg = true;
        try {
            const respuesta = await api<{
                memo?: { numero?: string | number };
                oficio?: { numero?: string | number };
            }>('POST', `/api/v1/registros/${editandoRegId}/generar`, {});
            const memo = respuesta.memo?.numero ?? '';
            const oficio = respuesta.oficio?.numero ?? '';
            app.avisar(`Memo ${memo} y oficio ${oficio} generados`);
            await cargarDetalleRegistro(editandoRegId);
            await cargarRegistros(false);
        } catch (error) {
            errorFormularioReg = String(error);
            app.avisar(errorFormularioReg, 'error');
        } finally {
            generandoReg = false;
        }
    }

    function formatoRegistroDeshabilitado(clave: string): boolean {
        if (clave === 'acuerdo-inicio') {
            return !formReg.fechamemo.trim() || !formReg.memoatencion.trim();
        }
        if (clave === 'dictamen') return !formReg.numerodedictamen.trim();
        if (clave === 'memorandum') return !formReg.memodireccion.trim();
        return false;
    }

    function motivoFormatoDeshabilitado(clave: string): string {
        if (clave === 'acuerdo-inicio') return 'Requiere fecha del memorial y memoria de atención';
        if (clave === 'dictamen') return 'Requiere número de dictamen';
        if (clave === 'memorandum') return 'Requiere Memo de dirección';
        return '';
    }

    async function generarFormatoRegistro(clave: string) {
        if (!editandoRegId || generandoFormatoReg) return;
        const formato = FORMATOS_REGISTRO.find((item) => item.clave === clave);
        if (!formato) return;
        errorFormularioReg = '';
        generandoFormatoReg = clave;
        try {
            const respuesta = await api<{ ok?: boolean; nombre?: string; ruta?: string }>(
                'POST',
                `/api/v1/registros/${editandoRegId}/formato/${clave}`,
                {}
            );
            if (!respuesta.ruta) return;
            app.avisar(`Formato "${formato.etiqueta}" guardado en ${respuesta.ruta}`);
        } catch (error) {
            errorFormularioReg = String(error);
            app.avisar(errorFormularioReg, 'error');
        } finally {
            generandoFormatoReg = null;
        }
    }
</script>

<svelte:window onclick={cerrarMenuColumnas} onkeydown={alPresionarTecla} />

{#snippet campoJsonConfig(
    campoBase: JsonCampo,
    campo: ConfigCampoJson,
    anchoCompleto: boolean
)}
    {#if campo.tipo === 'radio' && campo.opciones}
        <div class={anchoCompleto ? 'block sm:col-span-2 lg:col-span-3' : 'block'}>
            <span class="mb-1 block text-xs font-medium text-slate-600">{campo.etiqueta}</span>
            <div class="flex flex-wrap gap-3 text-sm text-slate-700">
                {#each campo.opciones as opcion (opcion.valor)}
                    <label class="flex cursor-pointer items-center gap-1.5">
                        <input
                            class="h-4 w-4 border-slate-300 accent-institucional-600"
                            type="radio"
                            name={`${campoBase}-${campo.ruta.join('-')}`}
                            checked={valorOpcionCoincide(leerValorJson(campoBase, campo.ruta), opcion.valor)}
                            onchange={() => guardarValorJson(campoBase, campo.ruta, opcion.valor)}
                        />
                        <span>{opcion.etiqueta}</span>
                    </label>
                {/each}
            </div>
        </div>
    {:else if campo.tipo === 'checkboxlist' && campo.opciones}
        <div class={anchoCompleto ? 'block sm:col-span-2 lg:col-span-3' : 'block'}>
            <span class="mb-1 block text-xs font-medium text-slate-600">{campo.etiqueta}</span>
            <div class="grid grid-cols-1 gap-2 text-sm text-slate-700 sm:grid-cols-2">
                {#each campo.opciones as opcion (opcion.valor)}
                    <label class="flex cursor-pointer items-center gap-1.5">
                        <input
                            class="h-4 w-4 rounded border-slate-300 accent-institucional-600"
                            type="checkbox"
                            checked={listaContiene(campoBase, campo.ruta, opcion.valor)}
                            onchange={() => alternarValorListaJson(campoBase, campo.ruta, opcion.valor)}
                        />
                        <span>{opcion.etiqueta}</span>
                    </label>
                {/each}
            </div>
        </div>
    {:else if campo.tipo === 'textarea'}
        <label class={anchoCompleto ? 'block sm:col-span-2 lg:col-span-3' : 'block'}>
            <span class="mb-1 block text-xs font-medium text-slate-600">{campo.etiqueta}</span>
            <textarea
                class="campo min-h-[70px]"
                rows="2"
                value={textoJsonValor(leerValorJson(campoBase, campo.ruta))}
                oninput={(evento) => actualizarTextoJson(campoBase, campo.ruta, evento)}
            ></textarea>
        </label>
    {:else}
        <label class="block">
            <span class="mb-1 block text-xs font-medium text-slate-600">{campo.etiqueta}</span>
            <input
                class="campo"
                type={campo.tipo === 'fecha' ? 'date' : campo.tipo === 'numero' ? 'number' : 'text'}
                value={textoJsonValor(leerValorJson(campoBase, campo.ruta))}
                oninput={(evento) => actualizarTextoJson(campoBase, campo.ruta, evento)}
            />
        </label>
    {/if}
{/snippet}

{#snippet campoParContexto(
    titulo: string,
    campoOpcion: ConfigCampoJson,
    campoObs: ConfigCampoJson
)}
    <div class="rounded-lg border border-slate-200 p-3">
        <h5 class="mb-2 text-xs font-semibold text-slate-600">{titulo}</h5>
        <div class="grid gap-3 sm:grid-cols-2">
            {@render campoJsonConfig('contexto', campoOpcion, false)}
            {@render campoJsonConfig('contexto', campoObs, false)}
        </div>
    </div>
{/snippet}

{#if !modalFud}
<div class="space-y-4">
    <header class="space-y-1">
        <h2 class="flex items-center gap-2 text-lg font-semibold text-slate-800">
            <span>FUDs</span>
            {#if estadoFud}
                <span
                    class="inline-flex shrink-0 items-center justify-center"
                    role="status"
                    aria-live="polite"
                    aria-label={estadoBaseFudTexto}
                    title={estadoBaseFudTexto}
                >
                    <span
                        class="h-2.5 w-2.5 rounded-full ring-2 {baseFudEnLinea
                            ? 'bg-emerald-500 ring-emerald-100'
                            : 'bg-rose-500 ring-rose-100'}"
                        aria-hidden="true"
                    ></span>
                </span>
            {/if}
        </h2>
        <p class="text-sm text-slate-500">
            Formatos Únicos de Declaración, designaciones de asesores, catálogo de asesores y registros.
        </p>
    </header>

    {#if estadoFud && estadoFudVista && mostrarEstadoFud}
        <div
            class="flex flex-col gap-2 rounded-lg border border-slate-200 bg-white px-3 py-2 text-xs sm:flex-row sm:items-center sm:justify-between"
        >
            <div class="flex min-w-0 flex-col gap-1">
                <p
                    class="flex flex-wrap items-center gap-2 text-slate-700"
                    role="status"
                    aria-live="polite"
                >
                    <span class="insignia shrink-0 {estadoFudVista.clases}">
                        {estadoFudVista.etiqueta}
                    </span>
                    <span class="min-w-0 break-words text-slate-700">
                        {estadoFudVista.descripcion}
                    </span>
                </p>
                {#if estadoFud.ultimo_error}
                    <p class="break-words text-rose-700">
                        Último error: {estadoFud.ultimo_error}
                    </p>
                {/if}
            </div>
            {#if mostrarBotonSincronizar}
                <button
                    class="btn-secundario shrink-0 px-3 py-1.5 text-xs"
                    type="button"
                    disabled={sincronizandoFud}
                    onclick={sincronizarFud}
                >
                    {sincronizandoFud ? 'Sincronizando…' : 'Sincronizar ahora'}
                </button>
            {/if}
        </div>
    {/if}

    <div class="border-b border-slate-200">
        <div class="-mb-px flex gap-1 overflow-x-auto" role="tablist" aria-label="Secciones de FUDs">
            {#if pestanasPermitidas.includes('fuds')}
                <button
                    type="button"
                    role="tab"
                    id="tab-fuds"
                    aria-selected={pestanaVisible === 'fuds'}
                    aria-controls="panel-fuds"
                    class="inline-flex items-center gap-2 whitespace-nowrap border-b-2 px-3 py-2 text-sm font-medium transition {pestanaVisible ===
                    'fuds'
                        ? 'border-institucional-500 text-institucional-700'
                        : 'border-transparent text-slate-500 hover:border-slate-300 hover:text-slate-700'}"
                    onclick={() => cambiarPestana('fuds')}
                >
                    <Icono nombre="documento" clase="h-4 w-4" />
                    FUDs
                </button>
            {/if}
            {#if pestanasPermitidas.includes('designaciones')}
                <button
                    type="button"
                    role="tab"
                    id="tab-designaciones"
                    aria-selected={pestanaVisible === 'designaciones'}
                    aria-controls="panel-designaciones"
                    class="inline-flex items-center gap-2 whitespace-nowrap border-b-2 px-3 py-2 text-sm font-medium transition {pestanaVisible ===
                    'designaciones'
                        ? 'border-institucional-500 text-institucional-700'
                        : 'border-transparent text-slate-500 hover:border-slate-300 hover:text-slate-700'}"
                    onclick={() => cambiarPestana('designaciones')}
                >
                    <Icono nombre="lista" clase="h-4 w-4" />
                    Designaciones
                </button>
            {/if}
            {#if pestanasPermitidas.includes('asesores')}
                <button
                    type="button"
                    role="tab"
                    id="tab-asesores"
                    aria-selected={pestanaVisible === 'asesores'}
                    aria-controls="panel-asesores"
                    class="inline-flex items-center gap-2 whitespace-nowrap border-b-2 px-3 py-2 text-sm font-medium transition {pestanaVisible ===
                    'asesores'
                        ? 'border-institucional-500 text-institucional-700'
                        : 'border-transparent text-slate-500 hover:border-slate-300 hover:text-slate-700'}"
                    onclick={() => cambiarPestana('asesores')}
                >
                    <Icono nombre="persona" clase="h-4 w-4" />
                    Asesores
                </button>
            {/if}
            {#if pestanasPermitidas.includes('registro')}
                <button
                    type="button"
                    role="tab"
                    id="tab-registro"
                    aria-selected={pestanaVisible === 'registro'}
                    aria-controls="panel-registro"
                    class="inline-flex items-center gap-2 whitespace-nowrap border-b-2 px-3 py-2 text-sm font-medium transition {pestanaVisible ===
                    'registro'
                        ? 'border-institucional-500 text-institucional-700'
                        : 'border-transparent text-slate-500 hover:border-slate-300 hover:text-slate-700'}"
                    onclick={() => cambiarPestana('registro')}
                >
                    <Icono nombre="lista" clase="h-4 w-4" />
                    Registro
                </button>
            {/if}
            {#if pestanasPermitidas.includes('historial')}
                <button
                    type="button"
                    role="tab"
                    id="tab-historial"
                    aria-selected={pestanaVisible === 'historial'}
                    aria-controls="panel-historial"
                    class="inline-flex items-center gap-2 whitespace-nowrap border-b-2 px-3 py-2 text-sm font-medium transition {pestanaVisible ===
                    'historial'
                        ? 'border-institucional-500 text-institucional-700'
                        : 'border-transparent text-slate-500 hover:border-slate-300 hover:text-slate-700'}"
                    onclick={() => cambiarPestana('historial')}
                >
                    <Icono nombre="lista" clase="h-4 w-4" />
                    Historial De Ayudas
                </button>
            {/if}
        </div>
    </div>

    {#if pestanaVisible === 'fuds'}
        <div
            id="panel-fuds"
            role="tabpanel"
            aria-labelledby="tab-fuds"
            class="tarjeta {menuColumnas ? 'overflow-visible' : 'overflow-hidden'}"
            aria-busy={fudCargando}
        >
            {#if fudCargando}
                <div class="h-0.5 w-full overflow-hidden bg-slate-100" aria-hidden="true">
                    <div class="h-full w-1/3 animate-pulse rounded-full bg-institucional-500"></div>
                </div>
            {/if}
            <div class="barra-herramientas">
                <div class="relative min-w-0 flex-1 sm:min-w-64">
                    <Icono
                        nombre="buscar"
                        clase="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400"
                    />
                    <input
                        class="campo border-transparent bg-slate-50 pl-9 focus:bg-white"
                        placeholder="Buscar por único, folio, víctima, CURP, carpeta o asesor…"
                        aria-label="Buscar FUDs"
                        bind:value={fudBuscar}
                        oninput={programarBusquedaFuds}
                        onkeydown={(evento) => {
                            if (evento.key === 'Enter') {
                                evento.preventDefault();
                                buscarFuds();
                            }
                        }}
                    />
                </div>
                <BotonIcono
                    nombre="buscar"
                    etiqueta="Buscar"
                    disabled={fudCargando}
                    onclick={buscarFuds}
                />
                {#if fudBuscar}
                    <button
                        class="rounded-md px-2 py-1 text-xs font-medium text-institucional-600 hover:bg-institucional-50"
                        type="button"
                        onclick={limpiarBusquedaFuds}
                    >
                        Limpiar
                    </button>
                {/if}
                <button
                    class="btn-secundario px-2.5 py-1.5 text-xs {filtrosAbiertos === 'fuds'
                        ? 'border-institucional-300 bg-institucional-50 text-institucional-700'
                        : ''}"
                    type="button"
                    aria-expanded={filtrosAbiertos === 'fuds'}
                    aria-controls="filtros-panel-fuds"
                    onclick={() => alternarPanelFiltros('fuds')}
                >
                    <Icono nombre="filtros" clase="h-4 w-4" />
                    {filtrosFudsActivos > 0
                        ? `Filtros avanzados (${filtrosFudsActivos})`
                        : 'Filtros avanzados'}
                </button>
                <div class="ml-auto flex items-center gap-1">
                    <div class="relative" bind:this={menuColumnasEl}>
                        <button
                            class="boton-icono {menuColumnas === 'fuds'
                                ? 'boton-icono-activo'
                                : ''}"
                            type="button"
                            aria-label="Columnas visibles de FUDs"
                            title="Columnas"
                            aria-haspopup="true"
                            aria-expanded={menuColumnas === 'fuds'}
                            onclick={() => alternarMenuColumnas('fuds')}
                        >
                            <Icono nombre="columnas" clase="h-4 w-4" />
                        </button>
                        {#if menuColumnas === 'fuds'}
                            <div
                                class="absolute right-0 z-20 mt-1 w-64 rounded-lg border border-slate-200 bg-white p-3 shadow-xl"
                                role="group"
                                aria-label="Columnas visibles de FUDs"
                            >
                                <div class="mb-2 flex items-center justify-between gap-2">
                                    <p
                                        class="text-xs font-semibold uppercase tracking-wide text-slate-500"
                                    >
                                        Columnas visibles
                                    </p>
                                    <button
                                        class="text-xs font-medium text-institucional-600 hover:underline"
                                        type="button"
                                        onclick={mostrarTodasColumnasFuds}
                                    >
                                        Mostrar todas
                                    </button>
                                </div>
                                <div class="space-y-1">
                                    {#each COLUMNAS_FUDS as columna}
                                        <label class="flex items-center gap-2 text-sm text-slate-700">
                                            <input
                                                type="checkbox"
                                                checked={columnasFuds[columna.clave]}
                                                disabled={columnasFuds[columna.clave] &&
                                                    columnasFudsVisibles === 1}
                                                onchange={(evento) =>
                                                    alternarColumnaFuds(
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
                    <BotonIcono
                        nombre="actualizar"
                        etiqueta="Actualizar"
                        disabled={fudCargando}
                        onclick={() => cargarFuds()}
                    />
                    {#if app.permiso('fud:crear')}
                        <button
                            class="btn-primario ml-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={abrirNuevoFud}
                        >
                            <Icono nombre="mas" clase="h-3.5 w-3.5" />
                            Nuevo FUD
                        </button>
                    {/if}
                </div>
            </div>

            {#if filtrosFudsActivos > 0}
                <div
                    class="flex flex-wrap items-center gap-1.5 border-b border-slate-100 bg-slate-50/60 px-3 py-2"
                    role="group"
                    aria-label="Filtros activos de FUDs"
                >
                    <span class="text-[11px] font-semibold uppercase tracking-wide text-slate-500">
                        Filtros activos
                    </span>
                    {#each resumenFiltrosFuds as filtro}
                        <span class="insignia bg-institucional-50 text-institucional-700">
                            {filtro}
                        </span>
                    {/each}
                    <button
                        class="ml-auto text-xs font-medium text-institucional-600 hover:underline"
                        type="button"
                        onclick={limpiarFiltrosFuds}
                    >
                        Limpiar filtros
                    </button>
                </div>
            {/if}

            <div
                id="filtros-panel-fuds"
                class="border-b border-slate-200 bg-slate-50/60 px-3 py-3"
                role="region"
                aria-label="Filtros avanzados de FUDs"
                hidden={filtrosAbiertos !== 'fuds'}
            >
                <form
                    class="space-y-3"
                    onsubmit={(evento) => {
                        evento.preventDefault();
                        aplicarFiltrosFuds();
                    }}
                >
                    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                        <fieldset class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            <legend class="mb-1">Rango de edades</legend>
                            <div class="flex items-end gap-2">
                                <label
                                    class="flex min-w-0 flex-1 flex-col gap-1 font-normal text-slate-600"
                                >
                                    Edad mínima
                                    <span class="relative flex items-center">
                                        <input
                                            class="campo py-1.5 pr-10 text-sm"
                                            type="number"
                                            min="0"
                                            max="150"
                                            step="1"
                                            inputmode="numeric"
                                            placeholder="Ej. 18"
                                            value={filtrosFuds.edad_min}
                                            oninput={(evento) =>
                                                (filtrosFuds.edad_min = evento.currentTarget.value)}
                                        />
                                        <span
                                            class="pointer-events-none absolute right-2 text-[11px] font-medium text-slate-400"
                                        >
                                            años
                                        </span>
                                    </span>
                                </label>
                                <label
                                    class="flex min-w-0 flex-1 flex-col gap-1 font-normal text-slate-600"
                                >
                                    Edad máxima
                                    <span class="relative flex items-center">
                                        <input
                                            class="campo py-1.5 pr-10 text-sm"
                                            type="number"
                                            min="0"
                                            max="150"
                                            step="1"
                                            inputmode="numeric"
                                            placeholder="Ej. 60"
                                            value={filtrosFuds.edad_max}
                                            oninput={(evento) =>
                                                (filtrosFuds.edad_max = evento.currentTarget.value)}
                                        />
                                        <span
                                            class="pointer-events-none absolute right-2 text-[11px] font-medium text-slate-400"
                                        >
                                            años
                                        </span>
                                    </span>
                                </label>
                            </div>
                        </fieldset>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Año
                            <input
                                class="campo py-1.5 text-sm"
                                type="number"
                                min="2000"
                                max="2099"
                                step="1"
                                inputmode="numeric"
                                placeholder="Todos (2000–2099)"
                                value={filtrosFuds.year}
                                oninput={(evento) => (filtrosFuds.year = evento.currentTarget.value)}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Sexo de la víctima
                            <select
                                class="campo py-1.5 text-sm"
                                bind:value={filtrosFuds.sexo_victima}
                            >
                                <option value="">Todos</option>
                                <option value="Hombre">Hombre</option>
                                <option value="Mujer">Mujer</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Tipo de víctima
                            <select class="campo py-1.5 text-sm" bind:value={filtrosFuds.tipovictima}>
                                <option value="">Todos</option>
                                <option value="1">1 Víctima directa</option>
                                <option value="2">2 Víctima indirecta</option>
                                <option value="3">3 Víctima potencial</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Municipio de hechos
                            <input
                                class="campo py-1.5 text-sm"
                                type="text"
                                placeholder="Ej. Puebla"
                                bind:value={filtrosFuds.municipio_hechos}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Delito
                            <input
                                class="campo py-1.5 text-sm"
                                type="text"
                                placeholder="Texto del delito"
                                bind:value={filtrosFuds.delito}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Asesor actual
                            <input
                                class="campo py-1.5 text-sm"
                                type="text"
                                placeholder="Nombre del asesor"
                                bind:value={filtrosFuds.asesor}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Fecha desde
                            <input
                                class="campo py-1.5 text-sm"
                                type="date"
                                bind:value={filtrosFuds.fecha_desde}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Fecha hasta
                            <input
                                class="campo py-1.5 text-sm"
                                type="date"
                                bind:value={filtrosFuds.fecha_hasta}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Con documentos
                            <select
                                class="campo py-1.5 text-sm"
                                bind:value={filtrosFuds.con_documentos}
                            >
                                <option value="">Cualquiera</option>
                                <option value="true">Sí</option>
                                <option value="false">No</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Con asesor
                            <select class="campo py-1.5 text-sm" bind:value={filtrosFuds.con_asesor}>
                                <option value="">Cualquiera</option>
                                <option value="true">Sí</option>
                                <option value="false">No</option>
                            </select>
                        </label>
                    </div>
                    <div class="flex flex-wrap items-center justify-end gap-2">
                        <button
                            class="btn-secundario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={limpiarFiltrosFuds}
                        >
                            Limpiar filtros
                        </button>
                        <button
                            class="btn-secundario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={cerrarPanelFiltros}
                        >
                            Cerrar
                        </button>
                        <button class="btn-primario px-3 py-1.5 text-xs" type="submit">
                            Aplicar filtros
                        </button>
                    </div>
                </form>
            </div>

            {#if fudCargando && fuds.length === 0}
                <div class="space-y-3 p-4" aria-hidden="true">
                    {#each Array(6) as _fila}
                        <div class="flex items-center gap-3">
                            <div class="h-4 w-24 animate-pulse rounded bg-slate-100"></div>
                            <div class="h-4 flex-1 animate-pulse rounded bg-slate-100"></div>
                            <div class="hidden h-4 w-20 animate-pulse rounded bg-slate-100 sm:block"></div>
                            <div class="h-4 w-16 animate-pulse rounded bg-slate-100"></div>
                        </div>
                    {/each}
                </div>
                <p class="sr-only" role="status">Cargando FUDs…</p>
            {:else if fudError}
                <div
                    class="flex flex-col items-center gap-3 px-4 py-12 text-center"
                    role="alert"
                >
                    <Icono nombre="alerta" clase="h-8 w-8 text-rose-500" />
                    <div>
                        <p class="text-sm font-medium text-slate-700">No se pudieron cargar los FUDs</p>
                        <p class="mx-auto mt-1 max-w-md break-words text-xs text-rose-600">
                            {fudError}
                        </p>
                    </div>
                    <button
                        class="btn-secundario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={() => cargarFuds()}
                    >
                        Reintentar
                    </button>
                </div>
            {:else if fuds.length === 0}
                <div class="flex flex-col items-center gap-2 px-4 py-12 text-center">
                    <Icono nombre="documento" clase="h-8 w-8 text-slate-300" />
                    <p class="text-sm font-medium text-slate-700">
                        {filtrosFudsActivos > 0
                            ? 'No hay resultados con los filtros seleccionados.'
                            : fudBuscar
                              ? 'Sin resultados'
                              : 'Aún no hay FUDs registrados'}
                    </p>
                    <p class="max-w-sm text-xs text-slate-500">
                        {filtrosFudsActivos > 0
                            ? 'Pruebe con otros filtros o límpielos para ampliar la búsqueda.'
                            : fudBuscar
                              ? 'Pruebe con otros términos de búsqueda o limpie el filtro.'
                              : 'Cree el primer FUD para comenzar el registro.'}
                    </p>
                    {#if filtrosFudsActivos > 0 || fudBuscar}
                        <div class="mt-1 flex flex-wrap justify-center gap-2">
                            {#if filtrosFudsActivos > 0}
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    onclick={limpiarFiltrosFuds}
                                >
                                    Limpiar filtros
                                </button>
                            {/if}
                            {#if fudBuscar}
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    onclick={limpiarBusquedaFuds}
                                >
                                    Limpiar búsqueda
                                </button>
                            {/if}
                        </div>
                    {:else if app.permiso('fud:crear')}
                        <button
                            class="btn-primario mt-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={abrirNuevoFud}
                        >
                            <Icono nombre="mas" clase="h-3.5 w-3.5" />
                            Nuevo FUD
                        </button>
                    {/if}
                </div>
            {:else}
                <div class="hidden max-h-[64vh] overflow-auto md:block">
                    <table class="tabla min-w-[1180px]">
                        <thead>
                            <tr>
                                {#if columnasFuds.unico}<th>Único</th>{/if}
                                {#if columnasFuds.folioFUD}<th>Folio FUD</th>{/if}
                                {#if columnasFuds.registro}<th>Registro</th>{/if}
                                {#if columnasFuds.victima}<th>Víctima</th>{/if}
                                {#if columnasFuds.sexo}<th>Sexo</th>{/if}
                                {#if columnasFuds.edad}<th>Edad</th>{/if}
                                {#if columnasFuds.fecha}<th>Fecha</th>{/if}
                                {#if columnasFuds.municipio}<th>Municipio</th>{/if}
                                {#if columnasFuds.carpeta}<th>Carpeta</th>{/if}
                                {#if columnasFuds.asesor}<th>Asesor</th>{/if}
                                {#if columnasFuds.registrado_por}<th>Registrado por</th>{/if}
                                <th class="text-right">Acciones</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each fuds as fila (fila.id)}
                                {@const inactivo = esInactivo(fila.status)}
                                <tr class={inactivo ? 'opacity-70' : ''}>
                                    {#if columnasFuds.unico}
                                        <td class="whitespace-nowrap">
                                            <div class="flex flex-col gap-1">
                                                {#if app.permiso('fud:leer')}
                                                    <button
                                                        class="w-fit font-mono text-xs font-semibold text-institucional-700 underline decoration-dotted underline-offset-2 hover:text-institucional-800 disabled:opacity-60"
                                                        type="button"
                                                        title="Abrir formulario del FUD"
                                                        aria-label={`Abrir formulario del FUD ${fila.unico || fila.folioFUD || fila.id}`}
                                                        onclick={() => abrirEdicionFud(fila)}
                                                    >
                                                        {fila.unico || fila.folioFUD || '—'}
                                                    </button>
                                                {:else}
                                                    <span
                                                        class="font-mono text-xs font-semibold text-institucional-700"
                                                    >
                                                        {fila.unico || fila.folioFUD || '—'}
                                                    </span>
                                                {/if}
                                                {#if inactivo}
                                                    <span
                                                        class="insignia w-fit bg-slate-200 text-slate-600"
                                                    >
                                                        Inactivo
                                                    </span>
                                                {/if}
                                            </div>
                                        </td>
                                    {/if}
                                    {#if columnasFuds.folioFUD}
                                        <td
                                            class="whitespace-nowrap font-mono text-xs text-slate-700"
                                        >
                                            {fila.folioFUD || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.registro}
                                        <td
                                            class="whitespace-nowrap font-mono text-xs text-slate-700"
                                        >
                                            {formatearRegistroFud(fila)}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.victima}
                                        <td class="max-w-64">
                                            <p
                                                class="truncate font-medium text-slate-800"
                                                title={fila.nombre_completo ?? ''}
                                            >
                                                {fila.nombre_completo || '—'}
                                            </p>
                                            {#if fila.curp}
                                                <p
                                                    class="truncate font-mono text-[11px] text-slate-500"
                                                    title={fila.curp}
                                                >
                                                    {fila.curp}
                                                </p>
                                            {/if}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.sexo}
                                        <td class="whitespace-nowrap text-xs text-slate-600">
                                            {fila.sexo || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.edad}
                                        <td class="whitespace-nowrap text-xs text-slate-600">
                                            {formatearEdadFud(fila.edad_victima)}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.fecha}
                                        <td class="whitespace-nowrap text-xs text-slate-600">
                                            {formatearFechaCorta(fila.fecha)}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.municipio}
                                        <td
                                            class="max-w-40 truncate text-xs text-slate-600"
                                            title={fila.municipio ?? ''}
                                        >
                                            {fila.municipio || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.carpeta}
                                        <td class="align-top">
                                            <p
                                                class="max-w-60 whitespace-normal break-words text-xs leading-5 text-slate-700"
                                                title={fila.carpeta ?? ''}
                                            >
                                                {fila.carpeta || '—'}
                                            </p>
                                            {#if fila.delito}
                                                <p
                                                    class="mt-0.5 max-w-60 whitespace-normal break-words text-[11px] leading-4 text-slate-500"
                                                    title={fila.delito}
                                                >
                                                    {fila.delito}
                                                </p>
                                            {/if}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.asesor}
                                        <td
                                            class="max-w-40 truncate text-xs text-slate-600"
                                            title={fila.asesor ?? ''}
                                        >
                                            {fila.asesor || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasFuds.registrado_por}
                                        <td
                                            class="max-w-36 truncate text-xs text-slate-600"
                                            title={fila.registrado_por ?? ''}
                                        >
                                            {fila.registrado_por || '—'}
                                        </td>
                                    {/if}
                                    <td class="whitespace-nowrap text-right">
                                        <div class="flex justify-end gap-1">
                                            {#if app.permiso('fud_documentos:leer')}
                                                <BotonIcono
                                                    nombre="documento"
                                                    etiqueta={`Documentos del FUD ${fila.unico ?? ''}`}
                                                    chico
                                                    onclick={() => abrirDocs(fila)}
                                                />
                                            {/if}
                                            {#if app.permiso('fud:imprimir')}
                                                <BotonIcono
                                                    nombre="pdf"
                                                    etiqueta={`Imprimir FUD ${fila.unico ?? fila.folioFUD ?? fila.id}`}
                                                    chico
                                                    disabled={imprimiendoFudId !== null}
                                                    extra={imprimiendoFudId === fila.id
                                                        ? 'animate-pulse'
                                                        : ''}
                                                    onclick={() => imprimirFud(fila)}
                                                />
                                            {/if}
                                            {#if perfilRegistro && app.permiso('registros:crear')}
                                                <BotonIcono
                                                    nombre="mas"
                                                    etiqueta={`Agregar al Registro ${fila.unico ?? fila.folioFUD ?? fila.id}`}
                                                    chico
                                                    disabled={agregandoRegistroFudId !== null}
                                                    extra={agregandoRegistroFudId === fila.id
                                                        ? 'animate-pulse'
                                                        : ''}
                                                    onclick={() => agregarFudAlRegistro(fila)}
                                                />
                                            {/if}
                                            {#if app.permiso('fud:editar')}
                                                <BotonIcono
                                                    nombre="editar"
                                                    etiqueta={`Editar FUD ${fila.unico ?? ''}`}
                                                    chico
                                                    onclick={() => abrirEdicionFud(fila)}
                                                />
                                            {/if}
                                            {#if app.esAdministrador() && !inactivo}
                                                <BotonIcono
                                                    nombre="eliminar"
                                                    etiqueta={`Desactivar FUD ${fila.unico ?? ''}`}
                                                    chico
                                                    peligro
                                                    disabled={fudAccionandoId === fila.id}
                                                    onclick={() => desactivarFud(fila)}
                                                />
                                            {/if}
                                        </div>
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>

                <ul class="divide-y divide-slate-100 md:hidden">
                    {#each fuds as fila (fila.id)}
                        {@const inactivo = esInactivo(fila.status)}
                        <li class="space-y-2 p-3 {inactivo ? 'opacity-70' : ''}">
                            <div class="flex items-start justify-between gap-2">
                                <div class="min-w-0">
                                    <p class="truncate font-medium text-slate-800">
                                        {fila.nombre_completo || 'Sin nombre'}
                                    </p>
                                    <p class="mt-0.5 font-mono text-[11px] text-institucional-700">
                                        {#if app.permiso('fud:leer')}
                                            <button
                                                class="underline decoration-dotted underline-offset-2 hover:text-institucional-800"
                                                type="button"
                                                title="Abrir formulario del FUD"
                                                onclick={() => abrirEdicionFud(fila)}
                                            >
                                                {fila.unico || '—'}
                                            </button>
                                        {:else}
                                            {fila.unico || '—'}
                                        {/if}
                                        · Folio {fila.folioFUD || '—'}
                                    </p>
                                </div>
                                {#if inactivo}
                                    <span class="insignia shrink-0 bg-slate-200 text-slate-600">
                                        Inactivo
                                    </span>
                                {/if}
                            </div>
                            <dl class="grid grid-cols-2 gap-x-3 gap-y-1 text-xs">
                                <div>
                                    <dt class="text-slate-500">Fecha</dt>
                                    <dd class="text-slate-700">{formatearFechaCorta(fila.fecha)}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Registro</dt>
                                    <dd class="text-slate-700">{formatearRegistroFud(fila)}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Sexo</dt>
                                    <dd class="text-slate-700">{fila.sexo || '—'}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Edad</dt>
                                    <dd class="text-slate-700">
                                        {formatearEdadFud(fila.edad_victima)}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Municipio</dt>
                                    <dd class="truncate text-slate-700">{fila.municipio || '—'}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Carpeta</dt>
                                    <dd class="whitespace-normal break-words text-slate-700">
                                        {fila.carpeta || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Asesor</dt>
                                    <dd class="truncate text-slate-700">{fila.asesor || '—'}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Registrado por</dt>
                                    <dd class="truncate text-slate-700">
                                        {fila.registrado_por || '—'}
                                    </dd>
                                </div>
                            </dl>
                            <div class="flex justify-end gap-1">
                                {#if app.permiso('fud_documentos:leer')}
                                    <BotonIcono
                                        nombre="documento"
                                        etiqueta={`Documentos del FUD ${fila.unico ?? ''}`}
                                        chico
                                        onclick={() => abrirDocs(fila)}
                                    />
                                {/if}
                                {#if app.permiso('fud:imprimir')}
                                    <BotonIcono
                                        nombre="pdf"
                                        etiqueta={`Imprimir FUD ${fila.unico ?? fila.folioFUD ?? fila.id}`}
                                        chico
                                        disabled={imprimiendoFudId !== null}
                                        extra={imprimiendoFudId === fila.id
                                            ? 'animate-pulse'
                                            : ''}
                                        onclick={() => imprimirFud(fila)}
                                    />
                                {/if}
                                {#if perfilRegistro && app.permiso('registros:crear')}
                                    <BotonIcono
                                        nombre="mas"
                                        etiqueta={`Agregar al Registro ${fila.unico ?? fila.folioFUD ?? fila.id}`}
                                        chico
                                        disabled={agregandoRegistroFudId !== null}
                                        extra={agregandoRegistroFudId === fila.id
                                            ? 'animate-pulse'
                                            : ''}
                                        onclick={() => agregarFudAlRegistro(fila)}
                                    />
                                {/if}
                                {#if app.permiso('fud:editar')}
                                    <BotonIcono
                                        nombre="editar"
                                        etiqueta={`Editar FUD ${fila.unico ?? ''}`}
                                        chico
                                        onclick={() => abrirEdicionFud(fila)}
                                    />
                                {/if}
                                {#if app.esAdministrador() && !inactivo}
                                    <BotonIcono
                                        nombre="eliminar"
                                        etiqueta={`Desactivar FUD ${fila.unico ?? ''}`}
                                        chico
                                        peligro
                                        disabled={fudAccionandoId === fila.id}
                                        onclick={() => desactivarFud(fila)}
                                    />
                                {/if}
                            </div>
                        </li>
                    {/each}
                </ul>
            {/if}

            <Paginacion
                pagina={fudPagina}
                paginas={fudPaginas}
                total={fudTotal}
                onCambiar={cambiarPaginaFuds}
            />
        </div>
    {:else if pestanaVisible === 'designaciones'}
        <div
            id="panel-designaciones"
            role="tabpanel"
            aria-labelledby="tab-designaciones"
            class="tarjeta {menuColumnas ? 'overflow-visible' : 'overflow-hidden'}"
            aria-busy={desCargando}
        >
            {#if desCargando}
                <div class="h-0.5 w-full overflow-hidden bg-slate-100" aria-hidden="true">
                    <div class="h-full w-1/3 animate-pulse rounded-full bg-institucional-500"></div>
                </div>
            {/if}
            <div class="barra-herramientas">
                <div class="relative min-w-0 flex-1 sm:min-w-56">
                    <Icono
                        nombre="buscar"
                        clase="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400"
                    />
                    <input
                        class="campo border-transparent bg-slate-50 pl-9 focus:bg-white"
                        placeholder="Buscar por FUD, víctima, asesor u oficio…"
                        aria-label="Buscar designaciones"
                        bind:value={desBuscar}
                        oninput={programarBusquedaDes}
                        onkeydown={(evento) => {
                            if (evento.key === 'Enter') {
                                evento.preventDefault();
                                buscarDes();
                            }
                        }}
                    />
                </div>
                <div class="relative w-28">
                    <input
                        class="campo border-transparent bg-slate-50 py-1.5 text-xs focus:bg-white"
                        placeholder="ID FUD"
                        aria-label="Filtrar por ID de FUD"
                        inputmode="numeric"
                        bind:value={desFiltroFudId}
                        oninput={programarBusquedaDes}
                        onkeydown={(evento) => {
                            if (evento.key === 'Enter') {
                                evento.preventDefault();
                                buscarDes();
                            }
                        }}
                    />
                </div>
                <BotonIcono
                    nombre="buscar"
                    etiqueta="Buscar"
                    disabled={desCargando}
                    onclick={buscarDes}
                />
                {#if desBuscar || desFiltroFudId}
                    <button
                        class="rounded-md px-2 py-1 text-xs font-medium text-institucional-600 hover:bg-institucional-50"
                        type="button"
                        onclick={limpiarFiltrosDes}
                    >
                        Limpiar
                    </button>
                {/if}
                <button
                    class="btn-secundario px-2.5 py-1.5 text-xs {filtrosAbiertos === 'designaciones'
                        ? 'border-institucional-300 bg-institucional-50 text-institucional-700'
                        : ''}"
                    type="button"
                    aria-expanded={filtrosAbiertos === 'designaciones'}
                    aria-controls="filtros-panel-designaciones"
                    onclick={() => alternarPanelFiltros('designaciones')}
                >
                    <Icono nombre="filtros" clase="h-4 w-4" />
                    {filtrosDesActivos > 0
                        ? `Filtros avanzados (${filtrosDesActivos})`
                        : 'Filtros avanzados'}
                </button>
                <div class="ml-auto flex items-center gap-1">
                    <div class="relative" bind:this={menuColumnasEl}>
                        <button
                            class="boton-icono {menuColumnas === 'designaciones'
                                ? 'boton-icono-activo'
                                : ''}"
                            type="button"
                            aria-label="Columnas visibles de designaciones"
                            title="Columnas"
                            aria-haspopup="true"
                            aria-expanded={menuColumnas === 'designaciones'}
                            onclick={() => alternarMenuColumnas('designaciones')}
                        >
                            <Icono nombre="columnas" clase="h-4 w-4" />
                        </button>
                        {#if menuColumnas === 'designaciones'}
                            <div
                                class="absolute right-0 z-20 mt-1 w-64 rounded-lg border border-slate-200 bg-white p-3 shadow-xl"
                                role="group"
                                aria-label="Columnas visibles de designaciones"
                            >
                                <div class="mb-2 flex items-center justify-between gap-2">
                                    <p
                                        class="text-xs font-semibold uppercase tracking-wide text-slate-500"
                                    >
                                        Columnas visibles
                                    </p>
                                    <button
                                        class="text-xs font-medium text-institucional-600 hover:underline"
                                        type="button"
                                        onclick={mostrarTodasColumnasDes}
                                    >
                                        Mostrar todas
                                    </button>
                                </div>
                                <div class="space-y-1">
                                    {#each COLUMNAS_DES as columna}
                                        <label class="flex items-center gap-2 text-sm text-slate-700">
                                            <input
                                                type="checkbox"
                                                checked={columnasDes[columna.clave]}
                                                disabled={columnasDes[columna.clave] &&
                                                    columnasDesVisibles === 1}
                                                onchange={(evento) =>
                                                    alternarColumnaDes(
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
                    <BotonIcono
                        nombre="actualizar"
                        etiqueta="Actualizar"
                        disabled={desCargando}
                        onclick={() => cargarDesignaciones()}
                    />
                    {#if app.permiso('designaciones:leer')}
                        <button
                            class="btn-secundario px-2.5 py-1.5 text-xs"
                            type="button"
                            disabled={exportandoDes || desCargando}
                            onclick={exportarDesignaciones}
                        >
                            <Icono nombre="descargar" clase="h-3.5 w-3.5" />
                            Exportar
                        </button>
                    {/if}
                    {#if app.permiso('designaciones:crear')}
                        <button
                            class="btn-primario ml-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={abrirNuevaDesignacion}
                        >
                            <Icono nombre="mas" clase="h-3.5 w-3.5" />
                            Nueva designación
                        </button>
                    {/if}
                </div>
            </div>

            {#if filtrosDesActivos > 0}
                <div
                    class="flex flex-wrap items-center gap-1.5 border-b border-slate-100 bg-slate-50/60 px-3 py-2"
                    role="group"
                    aria-label="Filtros activos de designaciones"
                >
                    <span class="text-[11px] font-semibold uppercase tracking-wide text-slate-500">
                        Filtros activos
                    </span>
                    {#each resumenFiltrosDes as filtro}
                        <span class="insignia bg-institucional-50 text-institucional-700">
                            {filtro}
                        </span>
                    {/each}
                    <button
                        class="ml-auto text-xs font-medium text-institucional-600 hover:underline"
                        type="button"
                        onclick={limpiarFiltrosAvanzadosDes}
                    >
                        Limpiar filtros
                    </button>
                </div>
            {/if}

            <div
                id="filtros-panel-designaciones"
                class="border-b border-slate-200 bg-slate-50/60 px-3 py-3"
                role="region"
                aria-label="Filtros avanzados de designaciones"
                hidden={filtrosAbiertos !== 'designaciones'}
            >
                <form
                    class="space-y-3"
                    onsubmit={(evento) => {
                        evento.preventDefault();
                        aplicarFiltrosDes();
                    }}
                >
                    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Estatus
                            <select class="campo py-1.5 text-sm" bind:value={filtrosDes.status}>
                                <option value="">Todas</option>
                                <option value="true">Activas</option>
                                <option value="false">Inactivas</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Asunto
                            <select class="campo py-1.5 text-sm" bind:value={filtrosDes.asunto}>
                                <option value="">Todos</option>
                                <option value="AA">AA</option>
                                <option value="RA">RA</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Asesor
                            <input
                                class="campo py-1.5 text-sm"
                                type="text"
                                placeholder="Nombre del asesor"
                                bind:value={filtrosDes.asesor}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Enviado
                            <select class="campo py-1.5 text-sm" bind:value={filtrosDes.enviado}>
                                <option value="">Cualquiera</option>
                                <option value="true">Sí</option>
                                <option value="false">No</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Fecha desde
                            <input
                                class="campo py-1.5 text-sm"
                                type="date"
                                bind:value={filtrosDes.fecha_desde}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Fecha hasta
                            <input
                                class="campo py-1.5 text-sm"
                                type="date"
                                bind:value={filtrosDes.fecha_hasta}
                            />
                        </label>
                    </div>
                    <div class="flex flex-wrap items-center justify-end gap-2">
                        <button
                            class="btn-secundario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={limpiarFiltrosAvanzadosDes}
                        >
                            Limpiar filtros
                        </button>
                        <button
                            class="btn-secundario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={cerrarPanelFiltros}
                        >
                            Cerrar
                        </button>
                        <button class="btn-primario px-3 py-1.5 text-xs" type="submit">
                            Aplicar filtros
                        </button>
                    </div>
                </form>
            </div>

            {#if desCargando && designaciones.length === 0}
                <div class="space-y-3 p-4" aria-hidden="true">
                    {#each Array(6) as _fila}
                        <div class="flex items-center gap-3">
                            <div class="h-4 w-24 animate-pulse rounded bg-slate-100"></div>
                            <div class="h-4 flex-1 animate-pulse rounded bg-slate-100"></div>
                            <div class="hidden h-4 w-20 animate-pulse rounded bg-slate-100 sm:block"></div>
                            <div class="h-4 w-16 animate-pulse rounded bg-slate-100"></div>
                        </div>
                    {/each}
                </div>
                <p class="sr-only" role="status">Cargando designaciones…</p>
            {:else if desError}
                <div class="flex flex-col items-center gap-3 px-4 py-12 text-center" role="alert">
                    <Icono nombre="alerta" clase="h-8 w-8 text-rose-500" />
                    <div>
                        <p class="text-sm font-medium text-slate-700">
                            No se pudieron cargar las designaciones
                        </p>
                        <p class="mx-auto mt-1 max-w-md break-words text-xs text-rose-600">
                            {desError}
                        </p>
                    </div>
                    <button
                        class="btn-secundario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={() => cargarDesignaciones()}
                    >
                        Reintentar
                    </button>
                </div>
            {:else if designaciones.length === 0}
                <div class="flex flex-col items-center gap-2 px-4 py-12 text-center">
                    <Icono nombre="lista" clase="h-8 w-8 text-slate-300" />
                    <p class="text-sm font-medium text-slate-700">
                        {filtrosDesActivos > 0
                            ? 'No hay resultados con los filtros seleccionados.'
                            : desBuscar || desFiltroFudId
                              ? 'Sin resultados'
                              : 'Aún no hay designaciones registradas'}
                    </p>
                    <p class="max-w-sm text-xs text-slate-500">
                        {filtrosDesActivos > 0
                            ? 'Pruebe con otros filtros o límpielos para ampliar la búsqueda.'
                            : desBuscar || desFiltroFudId
                              ? 'Pruebe con otros términos de búsqueda o limpie los filtros.'
                              : 'Asigne un asesor a un FUD para crear la primera designación.'}
                    </p>
                    {#if filtrosDesActivos > 0 || desBuscar || desFiltroFudId}
                        <div class="mt-1 flex flex-wrap justify-center gap-2">
                            {#if filtrosDesActivos > 0}
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    onclick={limpiarFiltrosAvanzadosDes}
                                >
                                    Limpiar filtros
                                </button>
                            {/if}
                            {#if desBuscar || desFiltroFudId}
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    onclick={limpiarFiltrosDes}
                                >
                                    {filtrosDesActivos > 0 ? 'Limpiar búsqueda' : 'Limpiar filtros'}
                                </button>
                            {/if}
                        </div>
                    {:else if app.permiso('designaciones:crear')}
                        <button
                            class="btn-primario mt-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={abrirNuevaDesignacion}
                        >
                            <Icono nombre="mas" clase="h-3.5 w-3.5" />
                            Nueva designación
                        </button>
                    {/if}
                </div>
            {:else}
                <div class="hidden max-h-[64vh] overflow-auto md:block">
                    <table class="tabla min-w-[1120px]">
                        <thead>
                            <tr>
                                {#if columnasDes.fud}<th>FUD</th>{/if}
                                {#if columnasDes.victima}<th>Víctima</th>{/if}
                                {#if columnasDes.asesor}<th>Asesor</th>{/if}
                                {#if columnasDes.fecha}<th>Fecha</th>{/if}
                                {#if columnasDes.asunto}<th>Asunto</th>{/if}
                                {#if columnasDes.oficio}<th>Oficio SAJ</th>{/if}
                                {#if columnasDes.reg_oficialia}<th>Registro de oficialía</th>{/if}
                                {#if columnasDes.estatus}<th>Estatus</th>{/if}
                                <th class="text-right">Acciones</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each designaciones as fila (fila.id)}
                                {@const inactiva = esInactivo(fila.status)}
                                <tr class={inactiva ? 'opacity-70' : ''}>
                                    {#if columnasDes.fud}
                                        <td class="whitespace-nowrap">
                                            <p
                                                class="font-mono text-xs font-semibold text-institucional-700"
                                            >
                                                {fila.unico || '—'}
                                            </p>
                                            <p class="mt-0.5 text-[11px] text-slate-500">
                                                FUD {fila.fud_id}
                                            </p>
                                        </td>
                                    {/if}
                                    {#if columnasDes.victima}
                                        <td
                                            class="max-w-56 truncate text-xs text-slate-700"
                                            title={fila.victima ?? ''}
                                        >
                                            {fila.victima || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasDes.asesor}
                                        <td
                                            class="max-w-48 truncate text-xs text-slate-600"
                                            title={fila.asesor ?? ''}
                                        >
                                            {fila.asesor || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasDes.fecha}
                                        <td class="whitespace-nowrap text-xs text-slate-600">
                                            {formatearFechaCorta(fila.fecha)}
                                        </td>
                                    {/if}
                                    {#if columnasDes.asunto}
                                        <td>
                                            {#if fila.asunto}
                                                <span class="insignia {claseAsunto(fila.asunto)}">
                                                    {fila.asunto}
                                                </span>
                                            {:else}
                                                <span class="text-xs text-slate-400">—</span>
                                            {/if}
                                        </td>
                                    {/if}
                                    {#if columnasDes.oficio}
                                        <td
                                            class="whitespace-nowrap font-mono text-xs text-slate-600"
                                        >
                                            {fila.num_oficio_saj || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasDes.reg_oficialia}
                                        <td class="whitespace-nowrap font-mono text-xs text-slate-600">
                                            {#if fila.reg_oficialia}
                                                <button
                                                    class="text-institucional-700 underline decoration-dotted underline-offset-2 hover:text-institucional-800 disabled:cursor-wait disabled:opacity-60"
                                                    type="button"
                                                    title={`Abrir vista previa en Paperless-ngx: ${tituloDocumentoRegistroOficialia(
                                                        fila.reg_oficialia
                                                    )}`}
                                                    aria-label={`Abrir vista previa en Paperless-ngx del documento ${tituloDocumentoRegistroOficialia(
                                                        fila.reg_oficialia
                                                    )}`}
                                                    disabled={abriendoRegistroOficialiaId !== null}
                                                    onclick={() => abrirRegistroOficialia(fila)}
                                                >
                                                    {abriendoRegistroOficialiaId === fila.id
                                                        ? 'Abriendo…'
                                                        : fila.reg_oficialia}
                                                </button>
                                            {:else}
                                                <span class="text-slate-400">—</span>
                                            {/if}
                                        </td>
                                    {/if}
                                    {#if columnasDes.estatus}
                                        <td>
                                            <div class="flex flex-wrap items-center gap-1">
                                                <span
                                                    class="insignia {inactiva
                                                        ? 'bg-slate-200 text-slate-600'
                                                        : 'bg-emerald-100 text-emerald-700'}"
                                                >
                                                    {inactiva ? 'Inactiva' : 'Activa'}
                                                </span>
                                                {#if !esInactivo(fila.enviado) && fila.enviado}
                                                    <span class="insignia bg-sky-100 text-sky-700">
                                                        Enviada
                                                    </span>
                                                {/if}
                                            </div>
                                        </td>
                                    {/if}
                                    <td class="whitespace-nowrap text-right">
                                        <div class="flex justify-end gap-1">
                                            {#if app.permiso('designaciones:leer')}
                                                <BotonIcono
                                                    nombre="descargar"
                                                    etiqueta={`Generar Word de la designación del FUD ${fila.unico ?? ''}`}
                                                    chico
                                                    disabled={generandoWordDesId !== null || desAccionandoId === fila.id}
                                                    onclick={() => generarWordDesignacion(fila.id)}
                                                />
                                            {/if}
                                            {#if app.permiso('designaciones:editar')}
                                                <BotonIcono
                                                    nombre="editar"
                                                    etiqueta={`Editar designación del FUD ${fila.unico ?? ''}`}
                                                    chico
                                                    onclick={() => abrirEdicionDesignacion(fila)}
                                                />
                                            {/if}
                                            {#if app.permiso('designaciones:eliminar') && !inactiva}
                                                <BotonIcono
                                                    nombre="eliminar"
                                                    etiqueta={`Desactivar designación del FUD ${fila.unico ?? ''}`}
                                                    chico
                                                    peligro
                                                    disabled={desAccionandoId === fila.id}
                                                    onclick={() => desactivarDesignacion(fila)}
                                                />
                                            {/if}
                                        </div>
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>

                <ul class="divide-y divide-slate-100 md:hidden">
                    {#each designaciones as fila (fila.id)}
                        {@const inactiva = esInactivo(fila.status)}
                        <li class="space-y-2 p-3 {inactiva ? 'opacity-70' : ''}">
                            <div class="flex items-start justify-between gap-2">
                                <div class="min-w-0">
                                    <p class="font-mono text-xs font-semibold text-institucional-700">
                                        {fila.unico || '—'} · FUD {fila.fud_id}
                                    </p>
                                    <p class="mt-0.5 truncate text-sm font-medium text-slate-800">
                                        {fila.victima || 'Sin víctima registrada'}
                                    </p>
                                </div>
                                <div class="flex shrink-0 flex-wrap justify-end gap-1">
                                    {#if fila.asunto}
                                        <span class="insignia {claseAsunto(fila.asunto)}">
                                            {fila.asunto}
                                        </span>
                                    {/if}
                                    <span
                                        class="insignia {inactiva
                                            ? 'bg-slate-200 text-slate-600'
                                            : 'bg-emerald-100 text-emerald-700'}"
                                    >
                                        {inactiva ? 'Inactiva' : 'Activa'}
                                    </span>
                                </div>
                            </div>
                            <dl class="grid grid-cols-2 gap-x-3 gap-y-1 text-xs">
                                <div>
                                    <dt class="text-slate-500">Asesor</dt>
                                    <dd class="truncate text-slate-700">{fila.asesor || '—'}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Fecha</dt>
                                    <dd class="text-slate-700">{formatearFechaCorta(fila.fecha)}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Oficio SAJ</dt>
                                    <dd class="truncate font-mono text-slate-700">
                                        {fila.num_oficio_saj || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Registro de oficialía</dt>
                                    <dd class="truncate font-mono text-slate-700">
                                        {#if fila.reg_oficialia}
                                            <button
                                                class="text-institucional-700 underline decoration-dotted underline-offset-2 hover:text-institucional-800 disabled:opacity-60"
                                                type="button"
                                                disabled={abriendoRegistroOficialiaId !== null}
                                                onclick={() => abrirRegistroOficialia(fila)}
                                            >
                                                {abriendoRegistroOficialiaId === fila.id
                                                    ? 'Abriendo…'
                                                    : fila.reg_oficialia}
                                            </button>
                                        {:else}
                                            —
                                        {/if}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Enviada</dt>
                                    <dd class="text-slate-700">
                                        {!esInactivo(fila.enviado) && fila.enviado ? 'Sí' : 'No'}
                                    </dd>
                                </div>
                            </dl>
                            <div class="flex justify-end gap-1">
                                {#if app.permiso('designaciones:leer')}
                                    <BotonIcono
                                        nombre="descargar"
                                        etiqueta={`Generar Word de la designación del FUD ${fila.unico ?? ''}`}
                                        chico
                                        disabled={generandoWordDesId !== null || desAccionandoId === fila.id}
                                        onclick={() => generarWordDesignacion(fila.id)}
                                    />
                                {/if}
                                {#if app.permiso('designaciones:editar')}
                                    <BotonIcono
                                        nombre="editar"
                                        etiqueta={`Editar designación del FUD ${fila.unico ?? ''}`}
                                        chico
                                        onclick={() => abrirEdicionDesignacion(fila)}
                                    />
                                {/if}
                                {#if app.permiso('designaciones:eliminar') && !inactiva}
                                    <BotonIcono
                                        nombre="eliminar"
                                        etiqueta={`Desactivar designación del FUD ${fila.unico ?? ''}`}
                                        chico
                                        peligro
                                        disabled={desAccionandoId === fila.id}
                                        onclick={() => desactivarDesignacion(fila)}
                                    />
                                {/if}
                            </div>
                        </li>
                    {/each}
                </ul>
            {/if}

            <Paginacion
                pagina={desPagina}
                paginas={desPaginas}
                total={desTotal}
                onCambiar={cambiarPaginaDes}
            />
        </div>
    {:else if pestanaVisible === 'registro'}
        <div
            id="panel-registro"
            role="tabpanel"
            aria-labelledby="tab-registro"
            class="tarjeta {menuColumnas ? 'overflow-visible' : 'overflow-hidden'}"
            aria-busy={regCargando}
        >
            {#if regCargando}
                <div class="h-0.5 w-full overflow-hidden bg-slate-100" aria-hidden="true">
                    <div class="h-full w-1/3 animate-pulse rounded-full bg-institucional-500"></div>
                </div>
            {/if}
            {#if resumenReg || resumenRegCargando || resumenRegError}
                <div class="border-b border-slate-100 bg-slate-50/40 p-3 sm:p-4">
                    {#if resumenRegError && !resumenReg}
                        <div
                            class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-slate-200 bg-white px-3 py-2 text-xs text-slate-500"
                        >
                            <span class="min-w-0 break-words">
                                No se pudo cargar el resumen de registros:
                                <span class="font-medium text-slate-600">{resumenRegError}</span>
                            </span>
                            <button
                                class="btn-secundario px-2.5 py-1 text-xs"
                                type="button"
                                onclick={cargarResumenRegistros}
                            >
                                Reintentar
                            </button>
                        </div>
                    {:else}
                        <div class="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
                            {#if resumenRegCargando && !resumenReg}
                                {#each [1, 2, 3, 4] as _}
                                    <div
                                        class="h-[92px] animate-pulse rounded-xl border border-slate-200 bg-white"
                                    ></div>
                                {/each}
                            {:else if resumenReg}
                                {#each resumenReg.elementos as item (item.clave)}
                                    {@const faltan = item.meta - item.valor}
                                    {@const porcentaje = Math.min(
                                        100,
                                        Math.max(
                                            0,
                                            Math.round((item.valor / Math.max(item.meta, 1)) * 100)
                                        )
                                    )}
                                    <div
                                        class="rounded-xl border border-slate-200 bg-white p-3 shadow-sm"
                                    >
                                        <div class="flex items-center justify-between gap-2">
                                            <p class="text-xs font-medium text-slate-500">
                                                {item.titulo}
                                            </p>
                                            <span
                                                class="insignia {faltan > 0
                                                    ? 'bg-rose-50 text-rose-700'
                                                    : 'bg-emerald-50 text-emerald-700'}"
                                            >
                                                {faltan > 0 ? `Faltan ${faltan}` : 'Meta cumplida'}
                                            </span>
                                        </div>
                                        <p
                                            class="mt-2 text-2xl font-semibold tabular-nums tracking-tight text-institucional-700"
                                        >
                                            {item.valor}
                                        </p>
                                        <div
                                            class="mt-2 h-1.5 overflow-hidden rounded-full bg-slate-100"
                                        >
                                            <div
                                                class="h-full rounded-full bg-institucional-500 transition-all"
                                                style:width={porcentaje + '%'}
                                            ></div>
                                        </div>
                                        <p class="mt-1 text-[11px] text-slate-500">
                                            Meta: {item.meta} · {porcentaje}%
                                        </p>
                                    </div>
                                {/each}
                            {/if}
                        </div>
                    {/if}
                </div>
            {/if}
            <div class="barra-herramientas">
                <div class="relative min-w-0 flex-1 sm:min-w-64">
                    <Icono
                        nombre="buscar"
                        clase="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400"
                    />
                    <input
                        class="campo border-transparent bg-slate-50 pl-9 focus:bg-white"
                        placeholder="Buscar por CURP, registro, víctima, familiar, delito o municipio…"
                        aria-label="Buscar registros"
                        bind:value={filtrosReg.buscar}
                        oninput={programarBusquedaReg}
                        onkeydown={(evento) => {
                            if (evento.key === 'Enter') {
                                evento.preventDefault();
                                buscarReg();
                            }
                        }}
                    />
                </div>
                <BotonIcono
                    nombre="buscar"
                    etiqueta="Buscar"
                    disabled={regCargando}
                    onclick={buscarReg}
                />
                {#if filtrosReg.buscar}
                    <button
                        class="rounded-md px-2 py-1 text-xs font-medium text-institucional-600 hover:bg-institucional-50"
                        type="button"
                        onclick={limpiarBusquedaReg}
                    >
                        Limpiar
                    </button>
                {/if}
                <button
                    class="btn-secundario px-2.5 py-1.5 text-xs {filtrosAbiertos === 'registro'
                        ? 'border-institucional-300 bg-institucional-50 text-institucional-700'
                        : ''}"
                    type="button"
                    aria-expanded={filtrosAbiertos === 'registro'}
                    aria-controls="filtros-panel-registro"
                    onclick={() => alternarPanelFiltros('registro')}
                >
                    <Icono nombre="filtros" clase="h-4 w-4" />
                    {filtrosRegAvanzadosActivos > 0
                        ? `Filtros avanzados (${filtrosRegAvanzadosActivos})`
                        : 'Filtros avanzados'}
                </button>
                <div class="ml-auto flex items-center gap-1">
                    <div class="relative" bind:this={menuColumnasRegEl}>
                        <button
                            class="boton-icono {menuColumnas === 'registro'
                                ? 'boton-icono-activo'
                                : ''}"
                            type="button"
                            aria-label="Columnas visibles de registros"
                            title="Columnas"
                            aria-haspopup="true"
                            aria-expanded={menuColumnas === 'registro'}
                            onclick={() => alternarMenuColumnas('registro')}
                        >
                            <Icono nombre="columnas" clase="h-4 w-4" />
                        </button>
                        {#if menuColumnas === 'registro'}
                            <div
                                class="absolute right-0 z-20 mt-1 w-64 rounded-lg border border-slate-200 bg-white p-3 shadow-xl"
                                role="group"
                                aria-label="Columnas visibles de registros"
                            >
                                <div class="mb-2 flex items-center justify-between gap-2">
                                    <p
                                        class="text-xs font-semibold uppercase tracking-wide text-slate-500"
                                    >
                                        Columnas visibles
                                    </p>
                                    <button
                                        class="text-xs font-medium text-institucional-600 hover:underline"
                                        type="button"
                                        onclick={mostrarTodasColumnasReg}
                                    >
                                        Mostrar todas
                                    </button>
                                </div>
                                <div class="space-y-1">
                                    {#each COLUMNAS_REG as columna}
                                        <label class="flex items-center gap-2 text-sm text-slate-700">
                                            <input
                                                type="checkbox"
                                                checked={columnasReg[columna.clave]}
                                                disabled={columnasReg[columna.clave] &&
                                                    columnasRegVisibles === 1}
                                                onchange={(evento) =>
                                                    alternarColumnaReg(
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
                    <BotonIcono
                        nombre="actualizar"
                        etiqueta="Actualizar"
                        disabled={regCargando}
                        onclick={() => cargarRegistros()}
                    />
                    {#if perfilRegistro && app.permiso('registros:leer')}
                        <button
                            class="btn-secundario px-2.5 py-1.5 text-xs"
                            type="button"
                            disabled={exportandoReg || regCargando}
                            onclick={exportarRegistros}
                        >
                            <Icono nombre="descargar" clase="h-3.5 w-3.5" />
                            Exportar
                        </button>
                    {/if}
                </div>
            </div>

            {#if filtrosRegActivos > 0}
                <div
                    class="flex flex-wrap items-center gap-1.5 border-b border-slate-100 bg-slate-50/60 px-3 py-2"
                    role="group"
                    aria-label="Filtros activos de registros"
                >
                    <span class="text-[11px] font-semibold uppercase tracking-wide text-slate-500">
                        Filtros activos
                    </span>
                    {#each resumenFiltrosReg as filtro}
                        <span class="insignia bg-institucional-50 text-institucional-700">
                            {filtro}
                        </span>
                    {/each}
                    <button
                        class="ml-auto text-xs font-medium text-institucional-600 hover:underline"
                        type="button"
                        onclick={limpiarFiltrosReg}
                    >
                        Limpiar filtros
                    </button>
                </div>
            {/if}

            <div
                id="filtros-panel-registro"
                class="border-b border-slate-200 bg-slate-50/60 px-3 py-3"
                role="region"
                aria-label="Filtros avanzados de registros"
                hidden={filtrosAbiertos !== 'registro'}
            >
                <form
                    class="space-y-3"
                    onsubmit={(evento) => {
                        evento.preventDefault();
                        aplicarFiltrosReg();
                    }}
                >
                    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Con registro
                            <select
                                class="campo py-1.5 text-sm"
                                bind:value={filtrosReg.con_registro}
                            >
                                <option value="">Cualquiera</option>
                                <option value="true">Con registro</option>
                                <option value="false">Sin registro</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            INFO_GOB
                            <input
                                class="campo py-1.5 text-sm"
                                type="text"
                                placeholder="Ej. ENE"
                                bind:value={filtrosReg.info_gob}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            CONTROLR
                            <select class="campo py-1.5 text-sm" bind:value={filtrosReg.controlr}>
                                <option value="">Todos</option>
                                {#each ANIOS_REGISTRO as anio}
                                    <option value={anio}>{anio}</option>
                                {/each}
                                {#if filtrosReg.controlr && !ANIOS_REGISTRO.includes(filtrosReg.controlr)}
                                    <option value={filtrosReg.controlr}>{filtrosReg.controlr}</option>
                                {/if}
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Municipio
                            <input
                                class="campo py-1.5 text-sm"
                                type="text"
                                bind:value={filtrosReg.municipio}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            No. expediente desde
                            <input
                                class="campo py-1.5 text-sm"
                                type="number"
                                min="0"
                                step="1"
                                inputmode="numeric"
                                bind:value={filtrosReg.numeroexpediente_desde}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            No. expediente hasta
                            <input
                                class="campo py-1.5 text-sm"
                                type="number"
                                min="0"
                                step="1"
                                inputmode="numeric"
                                bind:value={filtrosReg.numeroexpediente_hasta}
                            />
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Año de expediente
                            <select
                                class="campo py-1.5 text-sm"
                                bind:value={filtrosReg.anio_expediente}
                            >
                                <option value="">Todos</option>
                                {#each ANIOS_REGISTRO as anio}
                                    <option value={anio}>{anio}</option>
                                {/each}
                                {#if filtrosReg.anio_expediente && !ANIOS_REGISTRO.includes(filtrosReg.anio_expediente)}
                                    <option value={filtrosReg.anio_expediente}>
                                        {filtrosReg.anio_expediente}
                                    </option>
                                {/if}
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Tipo de víctima
                            <select
                                class="campo py-1.5 text-sm"
                                bind:value={filtrosReg.tipodevictima}
                            >
                                <option value="">Todos</option>
                                <option value="1">1 Víctima Directa</option>
                                <option value="2">2 Víctima Indirecta</option>
                                <option value="3">3 Víctima Potencial</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Sexo
                            <select class="campo py-1.5 text-sm" bind:value={filtrosReg.sexo}>
                                <option value="">Todos</option>
                                <option value="Hombre">Hombre</option>
                                <option value="Mujer">Mujer</option>
                            </select>
                        </label>
                    </div>
                    <div class="flex flex-wrap items-center justify-end gap-2">
                        <button
                            class="btn-secundario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={limpiarFiltrosReg}
                        >
                            Limpiar filtros
                        </button>
                        <button
                            class="btn-secundario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={cerrarPanelFiltros}
                        >
                            Cerrar
                        </button>
                        <button class="btn-primario px-3 py-1.5 text-xs" type="submit">
                            Aplicar filtros
                        </button>
                    </div>
                </form>
            </div>

            {#if regCargando && registros.length === 0}
                <div class="space-y-3 p-4" aria-hidden="true">
                    {#each Array(6) as _fila}
                        <div class="flex items-center gap-3">
                            <div class="h-4 w-24 animate-pulse rounded bg-slate-100"></div>
                            <div class="h-4 flex-1 animate-pulse rounded bg-slate-100"></div>
                            <div class="hidden h-4 w-20 animate-pulse rounded bg-slate-100 sm:block"></div>
                            <div class="h-4 w-16 animate-pulse rounded bg-slate-100"></div>
                        </div>
                    {/each}
                </div>
                <p class="sr-only" role="status">Cargando registros…</p>
            {:else if regError}
                <div class="flex flex-col items-center gap-3 px-4 py-12 text-center" role="alert">
                    <Icono nombre="alerta" clase="h-8 w-8 text-rose-500" />
                    <div>
                        <p class="text-sm font-medium text-slate-700">
                            No se pudieron cargar los registros
                        </p>
                        <p class="mx-auto mt-1 max-w-md break-words text-xs text-rose-600">
                            {regError}
                        </p>
                    </div>
                    <button
                        class="btn-secundario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={() => cargarRegistros()}
                    >
                        Reintentar
                    </button>
                </div>
            {:else if registros.length === 0}
                <div class="flex flex-col items-center gap-2 px-4 py-12 text-center">
                    <Icono nombre="lista" clase="h-8 w-8 text-slate-300" />
                    <p class="text-sm font-medium text-slate-700">
                        {filtrosRegActivos > 0 || filtrosReg.buscar.trim()
                            ? 'No hay resultados con los filtros seleccionados.'
                            : 'Aún no hay registros capturados'}
                    </p>
                    <p class="max-w-sm text-xs text-slate-500">
                        {filtrosRegActivos > 0 || filtrosReg.buscar.trim()
                            ? 'Pruebe con otros filtros o límpielos para ampliar la búsqueda.'
                            : 'Cree el primer registro para comenzar.'}
                    </p>
                    {#if filtrosRegActivos > 0 || filtrosReg.buscar.trim()}
                        <div class="mt-1 flex flex-wrap justify-center gap-2">
                            {#if filtrosRegActivos > 0}
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    onclick={limpiarFiltrosReg}
                                >
                                    Limpiar filtros
                                </button>
                            {/if}
                            {#if filtrosReg.buscar.trim()}
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    onclick={limpiarBusquedaReg}
                                >
                                    Limpiar búsqueda
                                </button>
                            {/if}
                        </div>
                    {/if}
                </div>
            {:else}
                <div class="hidden max-h-[64vh] overflow-auto md:block">
                    <table class="tabla min-w-[1120px]">
                        <thead>
                            <tr>
                                {#each COLUMNAS_REG as columna (columna.clave)}
                                    {#if columnasReg[columna.clave]}
                                        <th>{columna.etiqueta}</th>
                                    {/if}
                                {/each}
                                <th class="text-right">Acciones</th>
                            </tr>
                            <tr>
                                {#each COLUMNAS_REG as columna (columna.clave)}
                                    {#if columnasReg[columna.clave]}
                                        <th class="p-1 align-top">
                                            <input
                                                class="campo h-7 min-w-[96px] px-2 py-1 text-xs font-normal"
                                                type="text"
                                                placeholder="Filtrar..."
                                                aria-label={`Filtrar por ${columna.etiqueta}`}
                                                title={`Filtrar por ${columna.etiqueta} (contiene)`}
                                                value={filtrosColumnasReg[columna.clave] ?? ''}
                                                oninput={(evento) =>
                                                    actualizarFiltroColumnaReg(
                                                        columna.clave,
                                                        evento.currentTarget.value
                                                    )}
                                                onkeydown={(evento) => {
                                                    if (evento.key === 'Enter') {
                                                        evento.preventDefault();
                                                        buscarReg();
                                                    }
                                                }}
                                            />
                                        </th>
                                    {/if}
                                {/each}
                                <th></th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each registros as fila (fila.id_db)}
                                <tr>
                                    {#each COLUMNAS_REG as columna (columna.clave)}
                                        {#if columnasReg[columna.clave]}
                                            {@const valor = valorColumnaReg(fila, columna.clave)}
                                            <td
                                                class={columna.clave === 'registro'
                                                    ? 'whitespace-nowrap'
                                                    : columna.clave === 'nombrevictima' ||
                                                        columna.clave === 'delitovictima' ||
                                                        columna.clave === 'nombredelfamiliar' ||
                                                        columna.clave === 'MUNICIPIO' ||
                                                        columna.clave === 'DEPENDENCIA'
                                                      ? 'max-w-60 truncate text-xs text-slate-600'
                                                      : 'whitespace-nowrap text-xs text-slate-600'}
                                                title={valor}
                                            >
                                                {#if columna.clave === 'registro'}
                                                    {#if app.permiso('registros:editar') &&
                                                    valor !== '—'}
                                                        <button
                                                            class="font-mono text-xs font-semibold text-institucional-700 hover:underline"
                                                            type="button"
                                                            title="Editar registro"
                                                            onclick={() =>
                                                                abrirEdicionRegistro(fila)}
                                                        >
                                                            {valor}
                                                        </button>
                                                    {:else}
                                                        <span
                                                            class="font-mono text-xs font-semibold text-institucional-700"
                                                        >
                                                            {valor}
                                                        </span>
                                                    {/if}
                                                {:else if columna.clave === 'id_db'}
                                                    <span
                                                        class="font-mono text-xs font-semibold text-slate-700"
                                                    >
                                                        {valor}
                                                    </span>
                                                {:else}
                                                    {valor}
                                                {/if}
                                            </td>
                                        {/if}
                                    {/each}
                                    <td class="whitespace-nowrap text-right">
                                        <div class="flex justify-end gap-1">
                                            {#if app.permiso('registros:editar')}
                                                <BotonIcono
                                                    nombre="editar"
                                                    etiqueta={`Editar registro ${etiquetaRegistroReg(
                                                        fila
                                                    )}`}
                                                    chico
                                                    onclick={() => abrirEdicionRegistro(fila)}
                                                />
                                            {/if}
                                            {#if app.esAdministrador()}
                                                <BotonIcono
                                                    nombre="eliminar"
                                                    etiqueta={`Eliminar registro ${etiquetaRegistroReg(
                                                        fila
                                                    )}`}
                                                    chico
                                                    peligro
                                                    disabled={regAccionandoId === fila.id_db}
                                                    onclick={() => eliminarRegistro(fila)}
                                                />
                                            {/if}
                                        </div>
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>

                <ul class="divide-y divide-slate-100 md:hidden">
                    {#each registros as fila (fila.id_db)}
                        {@const registroTexto = formatearRegistroReg(fila)}
                        <li class="space-y-2 p-3">
                            <div class="flex items-start justify-between gap-2">
                                <div class="min-w-0">
                                    {#if app.permiso('registros:editar') && registroTexto !== '—'}
                                        <button
                                            class="font-mono text-xs font-semibold text-institucional-700 hover:underline"
                                            type="button"
                                            onclick={() => abrirEdicionRegistro(fila)}
                                        >
                                            {registroTexto}
                                        </button>
                                    {:else}
                                        <p
                                            class="font-mono text-xs font-semibold text-institucional-700"
                                        >
                                            {registroTexto}
                                        </p>
                                    {/if}
                                    <p class="mt-0.5 truncate text-sm font-medium text-slate-800">
                                        {textoValor(fila.nombrevictima) || 'Sin víctima'}
                                    </p>
                                </div>
                                <span
                                    class="insignia shrink-0 bg-slate-100 font-mono text-slate-600"
                                >
                                    #{fila.id_db}
                                </span>
                            </div>
                            <dl class="grid grid-cols-2 gap-x-3 gap-y-1 text-xs">
                                <div>
                                    <dt class="text-slate-500">Folio FUD</dt>
                                    <dd class="truncate font-mono text-slate-700">
                                        {textoValor(fila.FolioFUD) || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Edad</dt>
                                    <dd class="text-slate-700">
                                        {textoValor(fila.EDAD) || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Sexo</dt>
                                    <dd class="text-slate-700">
                                        {textoValor(fila.sexocol2) || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Municipio</dt>
                                    <dd class="truncate text-slate-700">
                                        {textoValor(fila.MUNICIPIO) || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Control R</dt>
                                    <dd class="text-slate-700">
                                        {textoValor(fila.CONTROLR) || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Hojas</dt>
                                    <dd class="text-slate-700">
                                        {textoValor(fila.HOJAS) || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">RENAVI</dt>
                                    <dd class="truncate text-slate-700">
                                        {textoValor(fila.RENAVI) || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">BANAVIM</dt>
                                    <dd class="truncate text-slate-700">
                                        {textoValor(fila.CEDAVIM) || '—'}
                                    </dd>
                                </div>
                            </dl>
                            <div class="flex justify-end gap-1">
                                {#if app.permiso('registros:editar')}
                                    <BotonIcono
                                        nombre="editar"
                                        etiqueta={`Editar registro ${registroTexto}`}
                                        chico
                                        onclick={() => abrirEdicionRegistro(fila)}
                                    />
                                {/if}
                                {#if app.esAdministrador()}
                                    <BotonIcono
                                        nombre="eliminar"
                                        etiqueta={`Eliminar registro ${registroTexto}`}
                                        chico
                                        peligro
                                        disabled={regAccionandoId === fila.id_db}
                                        onclick={() => eliminarRegistro(fila)}
                                    />
                                {/if}
                            </div>
                        </li>
                    {/each}
                </ul>
            {/if}

            <Paginacion
                pagina={regPagina}
                paginas={regPaginas}
                total={regTotal}
                onCambiar={cambiarPaginaReg}
            />
        </div>
    {:else if pestanaVisible === 'asesores'}
        <div
            id="panel-asesores"
            role="tabpanel"
            aria-labelledby="tab-asesores"
            class="tarjeta {menuColumnas ? 'overflow-visible' : 'overflow-hidden'}"
            aria-busy={asesCargando}
        >
            {#if asesCargando}
                <div class="h-0.5 w-full overflow-hidden bg-slate-100" aria-hidden="true">
                    <div class="h-full w-1/3 animate-pulse rounded-full bg-institucional-500"></div>
                </div>
            {/if}
            <div class="barra-herramientas">
                <div class="relative min-w-0 flex-1 sm:min-w-64">
                    <Icono
                        nombre="buscar"
                        clase="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400"
                    />
                    <input
                        class="campo border-transparent bg-slate-50 pl-9 focus:bg-white"
                        placeholder="Buscar por nombre, correo o teléfono…"
                        aria-label="Buscar asesores"
                        bind:value={asesBuscar}
                        oninput={programarBusquedaAses}
                        onkeydown={(evento) => {
                            if (evento.key === 'Enter') {
                                evento.preventDefault();
                                buscarAses();
                            }
                        }}
                    />
                </div>
                <BotonIcono
                    nombre="buscar"
                    etiqueta="Buscar"
                    disabled={asesCargando}
                    onclick={buscarAses}
                />
                {#if asesBuscar}
                    <button
                        class="rounded-md px-2 py-1 text-xs font-medium text-institucional-600 hover:bg-institucional-50"
                        type="button"
                        onclick={limpiarBusquedaAses}
                    >
                        Limpiar
                    </button>
                {/if}
                <button
                    class="btn-secundario px-2.5 py-1.5 text-xs {filtrosAbiertos === 'asesores'
                        ? 'border-institucional-300 bg-institucional-50 text-institucional-700'
                        : ''}"
                    type="button"
                    aria-expanded={filtrosAbiertos === 'asesores'}
                    aria-controls="filtros-panel-asesores"
                    onclick={() => alternarPanelFiltros('asesores')}
                >
                    <Icono nombre="filtros" clase="h-4 w-4" />
                    {filtrosAsesActivos > 0
                        ? `Filtros avanzados (${filtrosAsesActivos})`
                        : 'Filtros avanzados'}
                </button>
                <div class="ml-auto flex items-center gap-1">
                    <div class="relative" bind:this={menuColumnasEl}>
                        <button
                            class="boton-icono {menuColumnas === 'asesores'
                                ? 'boton-icono-activo'
                                : ''}"
                            type="button"
                            aria-label="Columnas visibles de asesores"
                            title="Columnas"
                            aria-haspopup="true"
                            aria-expanded={menuColumnas === 'asesores'}
                            onclick={() => alternarMenuColumnas('asesores')}
                        >
                            <Icono nombre="columnas" clase="h-4 w-4" />
                        </button>
                        {#if menuColumnas === 'asesores'}
                            <div
                                class="absolute right-0 z-20 mt-1 w-64 rounded-lg border border-slate-200 bg-white p-3 shadow-xl"
                                role="group"
                                aria-label="Columnas visibles de asesores"
                            >
                                <div class="mb-2 flex items-center justify-between gap-2">
                                    <p
                                        class="text-xs font-semibold uppercase tracking-wide text-slate-500"
                                    >
                                        Columnas visibles
                                    </p>
                                    <button
                                        class="text-xs font-medium text-institucional-600 hover:underline"
                                        type="button"
                                        onclick={mostrarTodasColumnasAses}
                                    >
                                        Mostrar todas
                                    </button>
                                </div>
                                <div class="space-y-1">
                                    {#each COLUMNAS_ASES as columna}
                                        <label class="flex items-center gap-2 text-sm text-slate-700">
                                            <input
                                                type="checkbox"
                                                checked={columnasAses[columna.clave]}
                                                disabled={columnasAses[columna.clave] &&
                                                    columnasAsesVisibles === 1}
                                                onchange={(evento) =>
                                                    alternarColumnaAses(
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
                    <BotonIcono
                        nombre="actualizar"
                        etiqueta="Actualizar"
                        disabled={asesCargando}
                        onclick={() => cargarAsesores()}
                    />
                    {#if app.permiso('asesores:crear')}
                        <button
                            class="btn-primario ml-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={abrirNuevoAsesor}
                        >
                            <Icono nombre="mas" clase="h-3.5 w-3.5" />
                            Nuevo asesor
                        </button>
                    {/if}
                </div>
            </div>

            {#if filtrosAsesActivos > 0}
                <div
                    class="flex flex-wrap items-center gap-1.5 border-b border-slate-100 bg-slate-50/60 px-3 py-2"
                    role="group"
                    aria-label="Filtros activos de asesores"
                >
                    <span class="text-[11px] font-semibold uppercase tracking-wide text-slate-500">
                        Filtros activos
                    </span>
                    {#each resumenFiltrosAses as filtro}
                        <span class="insignia bg-institucional-50 text-institucional-700">
                            {filtro}
                        </span>
                    {/each}
                    <button
                        class="ml-auto text-xs font-medium text-institucional-600 hover:underline"
                        type="button"
                        onclick={limpiarFiltrosAvanzadosAses}
                    >
                        Limpiar filtros
                    </button>
                </div>
            {/if}

            <div
                id="filtros-panel-asesores"
                class="border-b border-slate-200 bg-slate-50/60 px-3 py-3"
                role="region"
                aria-label="Filtros avanzados de asesores"
                hidden={filtrosAbiertos !== 'asesores'}
            >
                <form
                    class="space-y-3"
                    onsubmit={(evento) => {
                        evento.preventDefault();
                        aplicarFiltrosAses();
                    }}
                >
                    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Estatus
                            <select class="campo py-1.5 text-sm" bind:value={filtrosAses.status}>
                                <option value="">Todos</option>
                                <option value="true">Activos</option>
                                <option value="false">Inactivos</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Sexo
                            <select class="campo py-1.5 text-sm" bind:value={filtrosAses.sexo}>
                                <option value="">Todos</option>
                                <option value="hombre">Hombre</option>
                                <option value="mujer">Mujer</option>
                                <option value="sin_definir">Sin definir</option>
                            </select>
                        </label>
                        <label class="flex flex-col gap-1 text-xs font-medium text-slate-700">
                            Con designaciones activas
                            <select
                                class="campo py-1.5 text-sm"
                                bind:value={filtrosAses.con_designaciones}
                            >
                                <option value="">Cualquiera</option>
                                <option value="true">Sí</option>
                                <option value="false">No</option>
                            </select>
                        </label>
                    </div>
                    <div class="flex flex-wrap items-center justify-end gap-2">
                        <button
                            class="btn-secundario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={limpiarFiltrosAvanzadosAses}
                        >
                            Limpiar filtros
                        </button>
                        <button
                            class="btn-secundario px-3 py-1.5 text-xs"
                            type="button"
                            onclick={cerrarPanelFiltros}
                        >
                            Cerrar
                        </button>
                        <button class="btn-primario px-3 py-1.5 text-xs" type="submit">
                            Aplicar filtros
                        </button>
                    </div>
                </form>
            </div>

            {#if asesCargando && asesores.length === 0}
                <div class="space-y-3 p-4" aria-hidden="true">
                    {#each Array(5) as _fila}
                        <div class="flex items-center gap-3">
                            <div class="h-4 w-32 animate-pulse rounded bg-slate-100"></div>
                            <div class="h-4 flex-1 animate-pulse rounded bg-slate-100"></div>
                            <div class="hidden h-4 w-20 animate-pulse rounded bg-slate-100 sm:block"></div>
                        </div>
                    {/each}
                </div>
                <p class="sr-only" role="status">Cargando asesores…</p>
            {:else if asesError}
                <div class="flex flex-col items-center gap-3 px-4 py-12 text-center" role="alert">
                    <Icono nombre="alerta" clase="h-8 w-8 text-rose-500" />
                    <div>
                        <p class="text-sm font-medium text-slate-700">
                            No se pudieron cargar los asesores
                        </p>
                        <p class="mx-auto mt-1 max-w-md break-words text-xs text-rose-600">
                            {asesError}
                        </p>
                    </div>
                    <button
                        class="btn-secundario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={() => cargarAsesores()}
                    >
                        Reintentar
                    </button>
                </div>
            {:else if asesores.length === 0}
                <div class="flex flex-col items-center gap-2 px-4 py-12 text-center">
                    <Icono nombre="persona" clase="h-8 w-8 text-slate-300" />
                    <p class="text-sm font-medium text-slate-700">
                        {filtrosAsesActivos > 0
                            ? 'No hay resultados con los filtros seleccionados.'
                            : asesBuscar
                              ? 'Sin resultados'
                              : 'Aún no hay asesores registrados'}
                    </p>
                    <p class="max-w-sm text-xs text-slate-500">
                        {filtrosAsesActivos > 0
                            ? 'Pruebe con otros filtros o límpielos para ampliar la búsqueda.'
                            : asesBuscar
                              ? 'Pruebe con otros términos de búsqueda o limpie el filtro.'
                              : 'Registre los asesores que pueden recibir designaciones.'}
                    </p>
                    {#if filtrosAsesActivos > 0 || asesBuscar}
                        <div class="mt-1 flex flex-wrap justify-center gap-2">
                            {#if filtrosAsesActivos > 0}
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    onclick={limpiarFiltrosAvanzadosAses}
                                >
                                    Limpiar filtros
                                </button>
                            {/if}
                            {#if asesBuscar}
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    onclick={limpiarBusquedaAses}
                                >
                                    Limpiar búsqueda
                                </button>
                            {/if}
                        </div>
                    {:else if app.permiso('asesores:crear')}
                        <button
                            class="btn-primario mt-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={abrirNuevoAsesor}
                        >
                            <Icono nombre="mas" clase="h-3.5 w-3.5" />
                            Nuevo asesor
                        </button>
                    {/if}
                </div>
            {:else}
                <div class="hidden max-h-[64vh] overflow-auto md:block">
                    <table class="tabla min-w-[900px]">
                        <thead>
                            <tr>
                                {#if columnasAses.nombre}<th>Nombre</th>{/if}
                                {#if columnasAses.correo}<th>Correo</th>{/if}
                                {#if columnasAses.telefono}<th>Teléfono</th>{/if}
                                {#if columnasAses.sexo}<th>Sexo</th>{/if}
                                {#if columnasAses.estatus}<th>Estatus</th>{/if}
                                {#if columnasAses.comentario}<th>Comentario</th>{/if}
                                <th class="text-right">Acciones</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each asesores as asesor (asesor.id)}
                                {@const activo = esAsesorActivo(asesor.status)}
                                <tr class={activo ? '' : 'opacity-70'}>
                                    {#if columnasAses.nombre}
                                        <td class="max-w-64">
                                            <p
                                                class="truncate font-medium text-slate-800"
                                                title={asesor.nombre ?? ''}
                                            >
                                                {asesor.nombre || '—'}
                                            </p>
                                            <p class="mt-0.5 font-mono text-[11px] text-slate-500">
                                                tempid: {asesor.tempid ?? '—'}
                                            </p>
                                        </td>
                                    {/if}
                                    {#if columnasAses.correo}
                                        <td
                                            class="max-w-52 truncate text-xs text-slate-600"
                                            title={asesor.correo ?? ''}
                                        >
                                            {asesor.correo || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasAses.telefono}
                                        <td
                                            class="whitespace-nowrap font-mono text-xs text-slate-600"
                                        >
                                            {asesor.telefono || '—'}
                                        </td>
                                    {/if}
                                    {#if columnasAses.sexo}
                                        <td class="whitespace-nowrap text-xs text-slate-600">
                                            {etiquetaSexo(asesor.sexo)}
                                        </td>
                                    {/if}
                                    {#if columnasAses.estatus}
                                        <td>
                                            <span
                                                class="insignia {activo
                                                    ? 'bg-emerald-100 text-emerald-700'
                                                    : 'bg-slate-200 text-slate-600'}"
                                            >
                                                {activo ? 'Activo' : 'Inactivo'}
                                            </span>
                                        </td>
                                    {/if}
                                    {#if columnasAses.comentario}
                                        <td
                                            class="max-w-56 truncate text-xs text-slate-600"
                                            title={asesor.comentario ?? ''}
                                        >
                                            {asesor.comentario || '—'}
                                        </td>
                                    {/if}
                                    <td class="whitespace-nowrap text-right">
                                        <div class="flex justify-end gap-1">
                                            {#if app.permiso('asesores:editar')}
                                                <BotonIcono
                                                    nombre="editar"
                                                    etiqueta={`Editar asesor ${asesor.nombre ?? ''}`}
                                                    chico
                                                    onclick={() => abrirEdicionAsesor(asesor)}
                                                />
                                            {/if}
                                            {#if app.permiso('asesores:eliminar') && activo}
                                                <BotonIcono
                                                    nombre="eliminar"
                                                    etiqueta={`Desactivar asesor ${asesor.nombre ?? ''}`}
                                                    chico
                                                    peligro
                                                    disabled={asesAccionandoId === asesor.id}
                                                    onclick={() => desactivarAsesor(asesor)}
                                                />
                                            {/if}
                                        </div>
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>

                <ul class="divide-y divide-slate-100 md:hidden">
                    {#each asesores as asesor (asesor.id)}
                        {@const activo = esAsesorActivo(asesor.status)}
                        <li class="space-y-2 p-3 {activo ? '' : 'opacity-70'}">
                            <div class="flex items-start justify-between gap-2">
                                <div class="min-w-0">
                                    <p class="truncate font-medium text-slate-800">
                                        {asesor.nombre || 'Sin nombre'}
                                    </p>
                                    <p class="mt-0.5 font-mono text-[11px] text-slate-500">
                                        tempid: {asesor.tempid ?? '—'}
                                    </p>
                                </div>
                                <span
                                    class="insignia shrink-0 {activo
                                        ? 'bg-emerald-100 text-emerald-700'
                                        : 'bg-slate-200 text-slate-600'}"
                                >
                                    {activo ? 'Activo' : 'Inactivo'}
                                </span>
                            </div>
                            <dl class="grid grid-cols-2 gap-x-3 gap-y-1 text-xs">
                                <div>
                                    <dt class="text-slate-500">Correo</dt>
                                    <dd class="truncate text-slate-700">{asesor.correo || '—'}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Teléfono</dt>
                                    <dd class="font-mono text-slate-700">
                                        {asesor.telefono || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Sexo</dt>
                                    <dd class="text-slate-700">{etiquetaSexo(asesor.sexo)}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Comentario</dt>
                                    <dd class="truncate text-slate-700">
                                        {asesor.comentario || '—'}
                                    </dd>
                                </div>
                            </dl>
                            <div class="flex justify-end gap-1">
                                {#if app.permiso('asesores:editar')}
                                    <BotonIcono
                                        nombre="editar"
                                        etiqueta={`Editar asesor ${asesor.nombre ?? ''}`}
                                        chico
                                        onclick={() => abrirEdicionAsesor(asesor)}
                                    />
                                {/if}
                                {#if app.permiso('asesores:eliminar') && activo}
                                    <BotonIcono
                                        nombre="eliminar"
                                        etiqueta={`Desactivar asesor ${asesor.nombre ?? ''}`}
                                        chico
                                        peligro
                                        disabled={asesAccionandoId === asesor.id}
                                        onclick={() => desactivarAsesor(asesor)}
                                    />
                                {/if}
                            </div>
                        </li>
                    {/each}
                </ul>
            {/if}

            <Paginacion
                pagina={asesPagina}
                paginas={asesPaginas}
                total={asesTotal}
                onCambiar={cambiarPaginaAses}
            />
        </div>
    {:else if pestanaVisible === 'historial'}
        <div
            id="panel-historial"
            role="tabpanel"
            aria-labelledby="tab-historial"
            class="tarjeta overflow-hidden"
            aria-busy={histCargando}
        >
            {#if histCargando}
                <div class="h-0.5 w-full overflow-hidden bg-slate-100" aria-hidden="true">
                    <div class="h-full w-1/3 animate-pulse rounded-full bg-institucional-500"></div>
                </div>
            {/if}
            <div class="barra-herramientas">
                <div class="relative min-w-0 flex-1 sm:min-w-64">
                    <Icono
                        nombre="buscar"
                        clase="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400"
                    />
                    <input
                        class="campo border-transparent bg-slate-50 pl-9 focus:bg-white"
                        placeholder="Buscar por expediente, víctima, tipo, ámbito u observaciones…"
                        aria-label="Buscar historial de ayudas"
                        bind:value={histBuscar}
                        oninput={programarBusquedaHist}
                        onkeydown={(evento) => {
                            if (evento.key === 'Enter') {
                                evento.preventDefault();
                                buscarHist();
                            }
                        }}
                    />
                </div>
                <BotonIcono
                    nombre="buscar"
                    etiqueta="Buscar"
                    disabled={histCargando}
                    onclick={buscarHist}
                />
                {#if histBuscar}
                    <button
                        class="rounded-md px-2 py-1 text-xs font-medium text-institucional-600 hover:bg-institucional-50"
                        type="button"
                        onclick={limpiarBusquedaHist}
                    >
                        Limpiar
                    </button>
                {/if}
                <div class="ml-auto flex items-center gap-1">
                    <BotonIcono
                        nombre="actualizar"
                        etiqueta="Actualizar"
                        disabled={histCargando}
                        onclick={() => cargarHistorial()}
                    />
                    {#if app.permiso('fud:crear')}
                        <button
                            class="btn-primario ml-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={abrirNuevoHist}
                        >
                            <Icono nombre="mas" clase="h-3.5 w-3.5" />
                            Nuevo registro
                        </button>
                    {/if}
                </div>
            </div>

            {#if histCargando && !histListo}
                <div class="space-y-2 p-4" aria-hidden="true">
                    {#each Array(5) as _fila}
                        <div class="flex items-center gap-4">
                            <div class="h-4 w-32 animate-pulse rounded bg-slate-100"></div>
                            <div class="h-4 w-48 animate-pulse rounded bg-slate-100"></div>
                            <div class="hidden h-4 w-24 animate-pulse rounded bg-slate-100 sm:block"></div>
                        </div>
                    {/each}
                </div>
                <p class="sr-only" role="status">Cargando historial de ayudas…</p>
            {:else if histError}
                <div class="flex flex-col items-center gap-3 px-4 py-12 text-center" role="alert">
                    <Icono nombre="alerta" clase="h-8 w-8 text-rose-500" />
                    <div>
                        <p class="text-sm font-medium text-slate-700">
                            No se pudo cargar el historial de ayudas
                        </p>
                        <p class="mx-auto mt-1 max-w-md break-words text-xs text-rose-600">
                            {histError}
                        </p>
                    </div>
                    <button
                        class="btn-secundario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={() => cargarHistorial()}
                    >
                        Reintentar
                    </button>
                </div>
            {:else if histoAyudas.length === 0}
                <div class="flex flex-col items-center gap-2 px-4 py-12 text-center">
                    <Icono nombre="lista" clase="h-8 w-8 text-slate-300" />
                    <p class="text-sm font-medium text-slate-700">
                        {histBuscar ? 'Sin resultados' : 'Aún no hay ayudas registradas'}
                    </p>
                    <p class="max-w-sm text-xs text-slate-500">
                        {histBuscar
                            ? 'Pruebe con otros términos de búsqueda o limpie el filtro.'
                            : 'Registre las ayudas otorgadas a las víctimas para llevar su historial.'}
                    </p>
                    {#if histBuscar}
                        <button
                            class="btn-secundario mt-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={limpiarBusquedaHist}
                        >
                            Limpiar búsqueda
                        </button>
                    {:else if app.permiso('fud:crear')}
                        <button
                            class="btn-primario mt-1 px-3 py-1.5 text-xs"
                            type="button"
                            onclick={abrirNuevoHist}
                        >
                            <Icono nombre="mas" clase="h-3.5 w-3.5" />
                            Nuevo registro
                        </button>
                    {/if}
                </div>
            {:else}
                <div class="hidden max-h-[64vh] overflow-auto md:block">
                    <table class="tabla min-w-[900px]">
                        <thead>
                            <tr>
                                <th>Expediente</th>
                                <th>Víctima</th>
                                <th>Fecha</th>
                                <th>Tipo</th>
                                <th>Ámbito</th>
                                <th>Usuario</th>
                                <th>Observaciones</th>
                                <th class="text-right">Acciones</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each histoAyudas as fila (fila.id)}
                                {@const expediente = fila.fud_unico || `#${fila.fud_id ?? '—'}`}
                                {@const victima =
                                    fila.victima_nombre || fila.nombre_victima || '—'}
                                <tr>
                                    <td class="font-mono text-xs font-medium text-institucional-700">
                                        {expediente}
                                    </td>
                                    <td class="max-w-56">
                                        <p
                                            class="truncate font-medium text-slate-800"
                                            title={victima}
                                        >
                                            {victima}
                                        </p>
                                    </td>
                                    <td class="whitespace-nowrap text-slate-600">
                                        {formatearFechaCorta(fila.fecha)}
                                    </td>
                                    <td class="whitespace-nowrap text-slate-600">
                                        {fila.tipo_ayuda || '—'}
                                    </td>
                                    <td class="max-w-44">
                                        <p class="truncate text-slate-600" title={fila.ambito ?? ''}>
                                            {fila.ambito || '—'}
                                        </p>
                                    </td>
                                    <td class="max-w-40">
                                        <p
                                            class="truncate text-slate-600"
                                            title={fila.usuario_nombre ?? ''}
                                        >
                                            {fila.usuario_nombre || '—'}
                                        </p>
                                    </td>
                                    <td class="max-w-64">
                                        <p
                                            class="truncate text-slate-600"
                                            title={fila.observaciones ?? ''}
                                        >
                                            {fila.observaciones || '—'}
                                        </p>
                                    </td>
                                    <td>
                                        <div class="flex justify-end gap-1">
                                            {#if app.permiso('fud:leer')}
                                                <BotonIcono
                                                    nombre="descargar"
                                                    etiqueta={`Generar recibo de la ayuda ${expediente}`}
                                                    chico
                                                    disabled={generandoReciboHistId !== null || histAccionandoId === fila.id}
                                                    onclick={() => generarReciboHist(fila.id)}
                                                />
                                            {/if}
                                            {#if app.permiso('fud:editar')}
                                                <BotonIcono
                                                    nombre="editar"
                                                    etiqueta={`Editar ayuda ${expediente}`}
                                                    chico
                                                    onclick={() => abrirEdicionHist(fila)}
                                                />
                                            {/if}
                                            {#if app.permiso('fud:eliminar')}
                                                <BotonIcono
                                                    nombre="eliminar"
                                                    etiqueta={`Eliminar ayuda ${expediente}`}
                                                    chico
                                                    peligro
                                                    disabled={histAccionandoId === fila.id}
                                                    onclick={() => eliminarHist(fila)}
                                                />
                                            {/if}
                                        </div>
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>

                <ul class="divide-y divide-slate-100 md:hidden">
                    {#each histoAyudas as fila (fila.id)}
                        {@const expediente = fila.fud_unico || `#${fila.fud_id ?? '—'}`}
                        {@const victima = fila.victima_nombre || fila.nombre_victima || '—'}
                        <li class="space-y-2 p-3">
                            <div class="flex items-start justify-between gap-2">
                                <div class="min-w-0">
                                    <p class="font-mono text-xs font-semibold text-institucional-700">
                                        {expediente}
                                    </p>
                                    <p class="truncate text-sm font-medium text-slate-800">
                                        {victima}
                                    </p>
                                </div>
                                <div class="flex shrink-0 gap-1">
                                    {#if app.permiso('fud:leer')}
                                        <BotonIcono
                                            nombre="descargar"
                                            etiqueta={`Generar recibo de la ayuda ${expediente}`}
                                            chico
                                            disabled={generandoReciboHistId !== null || histAccionandoId === fila.id}
                                            onclick={() => generarReciboHist(fila.id)}
                                        />
                                    {/if}
                                    {#if app.permiso('fud:editar')}
                                        <BotonIcono
                                            nombre="editar"
                                            etiqueta={`Editar ayuda ${expediente}`}
                                            chico
                                            onclick={() => abrirEdicionHist(fila)}
                                        />
                                    {/if}
                                    {#if app.permiso('fud:eliminar')}
                                        <BotonIcono
                                            nombre="eliminar"
                                            etiqueta={`Eliminar ayuda ${expediente}`}
                                            chico
                                            peligro
                                            disabled={histAccionandoId === fila.id}
                                            onclick={() => eliminarHist(fila)}
                                        />
                                    {/if}
                                </div>
                            </div>
                            <dl class="grid grid-cols-2 gap-x-3 gap-y-1 text-xs">
                                <div>
                                    <dt class="text-slate-500">Fecha</dt>
                                    <dd class="text-slate-700">
                                        {formatearFechaCorta(fila.fecha)}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Tipo</dt>
                                    <dd class="text-slate-700">{fila.tipo_ayuda || '—'}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Ámbito</dt>
                                    <dd class="truncate text-slate-700">{fila.ambito || '—'}</dd>
                                </div>
                                <div>
                                    <dt class="text-slate-500">Usuario</dt>
                                    <dd class="truncate text-slate-700">
                                        {fila.usuario_nombre || '—'}
                                    </dd>
                                </div>
                                <div class="col-span-2">
                                    <dt class="text-slate-500">Observaciones</dt>
                                    <dd class="text-slate-700">{fila.observaciones || '—'}</dd>
                                </div>
                            </dl>
                        </li>
                    {/each}
                </ul>
            {/if}

            <Paginacion
                pagina={histPagina}
                paginas={histPaginas}
                total={histTotal}
                onCambiar={cambiarPaginaHist}
            />
        </div>
    {/if}
</div>
{/if}

<!-- Modal de Historial De Ayudas -->
{#if modalHist}
    <Modal
        titulo={editandoHistId !== null ? 'Editar ayuda' : 'Nueva ayuda'}
        ancho={70}
        oncerrar={cerrarModalHist}
    >
        <form
            class="space-y-4"
            onsubmit={(evento) => {
                evento.preventDefault();
                guardarHist();
            }}
        >
            <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Delegación</span>
                    <select class="campo" required bind:value={formHist.delegacion}>
                        <option value="">Seleccione…</option>
                        {#each opcionesHist.delegaciones.length > 0
                            ? opcionesHist.delegaciones
                            : DELEGACIONES_HIST as delegacion}
                            <option value={delegacion}>{delegacion}</option>
                        {/each}
                    </select>
                </label>
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Fecha</span>
                    <input class="campo" type="date" required bind:value={formHist.fecha} />
                </label>
                <label class="block text-sm sm:col-span-2">
                    <span class="mb-1 block font-medium text-slate-600">Expediente (FUD)</span>
                    <input
                        class="campo font-mono text-sm"
                        autocomplete="off"
                        placeholder="Buscar por número de expediente o víctima…"
                        bind:value={histFudBuscar}
                        oninput={programarBusquedaFudHist}
                    />
                </label>
            </div>

            {#if histFudBuscando}
                <p class="text-xs text-slate-500" role="status">Buscando expedientes…</p>
            {:else if histFudResultados.length > 0}
                <ul
                    class="max-h-48 overflow-auto rounded-lg border border-slate-200 bg-white shadow-sm"
                    role="listbox"
                    aria-label="Resultados de expedientes"
                >
                    {#each histFudResultados as fud (fud.id)}
                        <li>
                            <button
                                type="button"
                                class="flex w-full items-center justify-between gap-3 px-3 py-2 text-left text-sm hover:bg-institucional-50"
                                onclick={() => seleccionarFudHist(fud)}
                            >
                                <span class="font-mono text-xs font-medium text-institucional-700">
                                    {fud.unico || `#${fud.id}`}
                                </span>
                                <span class="truncate text-slate-600">
                                    {fud.nombre_completo || '—'}
                                </span>
                            </button>
                        </li>
                    {/each}
                </ul>
            {/if}
            {#if formHist.fud_id}
                <p class="text-xs text-slate-500">
                    Expediente seleccionado:
                    <span class="font-mono font-medium text-slate-700">
                        {histFudBuscar || `#${formHist.fud_id}`}
                    </span>
                </p>
            {:else if !histFudBuscando && histFudBuscar.trim() && histFudResultados.length === 0}
                <p class="text-xs text-slate-500">Sin coincidencias para la búsqueda.</p>
            {/if}

            <div class="grid gap-3 sm:grid-cols-2">
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Tipo de ayuda</span>
                    <select
                        class="campo"
                        required
                        value={formHist.tipo_ayuda}
                        onchange={(evento) => {
                            formHist.tipo_ayuda = evento.currentTarget.value;
                            formHist.ambito = '';
                        }}
                    >
                        <option value="">Seleccione…</option>
                        {#each histTiposAyuda as tipo}
                            <option value={tipo}>{tipo}</option>
                        {/each}
                    </select>
                </label>
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Ámbito</span>
                    <select
                        class="campo"
                        required
                        disabled={!formHist.tipo_ayuda}
                        bind:value={formHist.ambito}
                    >
                        <option value="">
                            {formHist.tipo_ayuda ? 'Seleccione…' : 'Seleccione un tipo de ayuda'}
                        </option>
                        {#each histAmbitosAyuda as ambito}
                            <option value={ambito}>{ambito}</option>
                        {/each}
                    </select>
                </label>
            </div>

            <fieldset class="rounded-xl border border-slate-200 p-3">
                <legend class="px-1 text-xs font-semibold uppercase tracking-wide text-slate-500">
                    Persona que recibe el apoyo
                </legend>
                <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                    <label class="block text-sm">
                        <span class="mb-1 block font-medium text-slate-600">Nombre</span>
                        <input class="campo" maxlength="255" bind:value={formHist.nombre} />
                    </label>
                    <label class="block text-sm">
                        <span class="mb-1 block font-medium text-slate-600">
                            Calidad y/o Parentesco
                        </span>
                        <input class="campo" maxlength="255" bind:value={formHist.parentesco} />
                    </label>
                    <label class="block text-sm">
                        <span class="mb-1 block font-medium text-slate-600">Costo</span>
                        <input
                            class="campo"
                            type="number"
                            min="0"
                            step="0.01"
                            bind:value={formHist.costo}
                        />
                    </label>
                    <label class="block text-sm lg:col-span-3">
                        <span class="mb-1 block font-medium text-slate-600">Descripción</span>
                        <textarea
                            class="campo h-20 resize-y"
                            rows="3"
                            bind:value={formHist.comentario}
                        ></textarea>
                    </label>
                    <label class="block text-sm lg:col-span-3">
                        <span class="mb-1 block font-medium text-slate-600">Observaciones</span>
                        <textarea
                            class="campo h-20 resize-y"
                            rows="3"
                            bind:value={formHist.observaciones}
                        ></textarea>
                    </label>
                </div>
            </fieldset>

            {#if formHist.tipo_ayuda === 'MENTAL'}
                <fieldset class="rounded-xl border border-slate-200 p-3">
                    <legend
                        class="px-1 text-xs font-semibold uppercase tracking-wide text-slate-500"
                    >
                        Indicador de atención psicológica
                    </legend>
                    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">FOLIO</span>
                            <input
                                class="campo"
                                type="number"
                                min="0"
                                step="1"
                                bind:value={formHist.folio}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">
                                No. de Expediente T.S
                            </span>
                            <input
                                class="campo"
                                maxlength="50"
                                placeholder="Ej. 1752/2025"
                                bind:value={formHist.no_expediente_ts}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">
                                Nombre iniciales
                            </span>
                            <input
                                class="campo"
                                maxlength="20"
                                placeholder="Ej. J.C.B.A."
                                bind:value={formHist.nombre_iniciales}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">
                                Nombre de la víctima
                            </span>
                            <input
                                class="campo"
                                maxlength="255"
                                bind:value={formHist.nombre_victima}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">Sexo</span>
                            <select class="campo" bind:value={formHist.sexo}>
                                <option value="">Seleccione…</option>
                                <option value="HOMBRE">HOMBRE</option>
                                <option value="MUJER">MUJER</option>
                            </select>
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">Edad</span>
                            <input
                                class="campo"
                                type="number"
                                min="0"
                                max="130"
                                step="1"
                                bind:value={formHist.edad}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">Delito</span>
                            <input
                                class="campo"
                                maxlength="255"
                                placeholder="Ej. VIOLENCIA FAMILIAR"
                                bind:value={formHist.delito}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">Municipio</span>
                            <input
                                class="campo"
                                maxlength="255"
                                bind:value={formHist.municipio}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">
                                Tipo de víctima
                            </span>
                            <select class="campo" bind:value={formHist.tipo_victima}>
                                <option value="">Seleccione…</option>
                                <option value="VÍCTIMA DIRECTA">VÍCTIMA DIRECTA</option>
                                <option value="VÍCTIMA INDIRECTA">VÍCTIMA INDIRECTA</option>
                            </select>
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">
                                Modalidad de atención
                            </span>
                            <select class="campo" bind:value={formHist.modalidad}>
                                <option value="">Seleccione…</option>
                                <option value="PRESENCIAL">PRESENCIAL</option>
                                <option value="VIRTUAL">VIRTUAL</option>
                                <option value="ZOOM">ZOOM</option>
                                <option value="MEET">MEET</option>
                            </select>
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1 block font-medium text-slate-600">Psicóloga</span>
                            <select class="campo" bind:value={formHist.psicologa}>
                                <option value="">Seleccione…</option>
                                <option value="MARTHA">MARTHA</option>
                                <option value="SURY">SURY</option>
                                <option value="VIKKA">VIKKA</option>
                            </select>
                        </label>
                    </div>
                </fieldset>
            {/if}

            {#if errorFormHist}
                <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">
                    {errorFormHist}
                </p>
            {/if}

            <div class="flex flex-col-reverse gap-2 border-t border-slate-100 pt-4 sm:flex-row sm:justify-end">
                <button
                    class="btn-secundario"
                    type="button"
                    onclick={cerrarModalHist}
                    disabled={guardandoHist}
                >
                    Cancelar
                </button>
                <button class="btn-primario" type="submit" disabled={guardandoHist}>
                    {guardandoHist
                        ? 'Guardando…'
                        : editandoHistId !== null
                          ? 'Guardar cambios'
                          : 'Registrar ayuda'}
                </button>
            </div>
        </form>
    </Modal>
{/if}

<!-- Formulario de FUD -->
{#if modalFud}
    <div class="space-y-4">
        <header class="flex flex-wrap items-start justify-between gap-3">
            <div class="flex items-start gap-3">
                <button
                    class="btn-secundario px-2.5 py-1.5 text-xs"
                    type="button"
                    onclick={cerrarModalFud}
                    disabled={guardandoFud || duplicandoFudId !== null}
                >
                    ← Volver a FUDs
                </button>
                <div>
                    <h2 class="text-lg font-semibold tracking-tight text-slate-900">
                        {editandoFudId !== null ? 'Editar FUD' : 'Nuevo FUD'}
                    </h2>
                    <p class="mt-0.5 text-xs text-slate-500">
                        {editandoFudId !== null
                            ? 'Actualiza la información del formato FUD.'
                            : 'Captura la información del nuevo formato FUD.'}
                    </p>
                </div>
            </div>
            {#if editandoFudId !== null && app.permiso('fud:crear')}
                <button
                    class="btn-secundario px-3 py-1.5 text-xs"
                    type="button"
                    disabled={guardandoFud || duplicandoFudId !== null}
                    onclick={duplicarFudActual}
                >
                    <Icono nombre="duplicar" clase="h-3.5 w-3.5" />
                    {duplicandoFudId === editandoFudId ? 'Duplicando…' : 'Duplicar'}
                </button>
            {/if}
        </header>
        {#if cargandoDetalleFud}
            <div class="space-y-4" aria-busy="true" aria-label="Cargando FUD">
                {#each Array(3) as _seccion}
                    <div class="rounded-xl border border-slate-200 p-5">
                        <div class="h-4 w-40 animate-pulse rounded bg-slate-200"></div>
                        <div class="mt-4 grid gap-3 sm:grid-cols-3">
                            {#each Array(6) as _campo}
                                <div class="h-9 animate-pulse rounded-lg bg-slate-100"></div>
                            {/each}
                        </div>
                    </div>
                {/each}
            </div>
            <p class="sr-only" role="status">Cargando datos del FUD…</p>
        {:else if errorCargaFud}
            <div
                class="flex flex-col items-center gap-3 rounded-xl border border-rose-200 bg-rose-50/60 px-4 py-8 text-center"
                role="alert"
            >
                <Icono nombre="alerta" clase="h-8 w-8 text-rose-500" />
                <div>
                    <p class="text-sm font-medium text-rose-800">No se pudo cargar el FUD</p>
                    <p class="mx-auto mt-1 max-w-lg break-words text-xs text-rose-700">
                        {errorCargaFud}
                    </p>
                </div>
                <div class="flex gap-2">
                    <button
                        class="btn-secundario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={cerrarModalFud}
                    >
                        Cerrar
                    </button>
                    <button
                        class="btn-primario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={reintentarDetalleFud}
                    >
                        Reintentar
                    </button>
                </div>
            </div>
        {:else}
            <form
                class="space-y-4"
                onsubmit={(evento) => {
                    evento.preventDefault();
                    guardarFud();
                }}
            >
                <nav
                    class="sticky top-0 z-10 flex gap-1 overflow-x-auto rounded-xl border border-slate-200 bg-white px-3 py-2 shadow-sm"
                    aria-label="Secciones del formulario FUD"
                >
                    {#each SECCIONES_FUD as seccion (seccion.id)}
                        <button
                            class="shrink-0 rounded-full px-2.5 py-1 text-xs font-medium text-slate-600 transition hover:bg-institucional-50 hover:text-institucional-700"
                            type="button"
                            onclick={() => irASeccion(`fud-seccion-${seccion.id}`)}
                        >
                            {seccion.corto}
                        </button>
                    {/each}
                    <button
                        class="shrink-0 rounded-full px-2.5 py-1 text-xs font-medium text-slate-600 transition hover:bg-institucional-50 hover:text-institucional-700"
                        type="button"
                        onclick={() => irASeccion('fud-seccion-dano-medico')}
                    >
                        Daño médico
                    </button>
                    {#each DANOS_FORM as dano (dano.campo)}
                        <button
                            class="shrink-0 rounded-full px-2.5 py-1 text-xs font-medium text-slate-600 transition hover:bg-institucional-50 hover:text-institucional-700"
                            type="button"
                            onclick={() => irASeccion(`fud-seccion-${dano.id}`)}
                        >
                            {dano.corto}
                        </button>
                    {/each}
                    {#each SECCIONES_EXTRA as extra (extra.id)}
                        <button
                            class="shrink-0 rounded-full px-2.5 py-1 text-xs font-medium text-slate-600 transition hover:bg-institucional-50 hover:text-institucional-700"
                            type="button"
                            onclick={() => irASeccion(`fud-seccion-${extra.id}`)}
                        >
                            {extra.corto}
                        </button>
                    {/each}
                </nav>

                {#if editandoFudId !== null}
                    <p class="rounded-lg border border-slate-200 bg-slate-50 px-3 py-2 text-xs text-slate-600">
                        El número <span class="font-mono font-medium text-slate-800">único</span> no se
                        modifica durante la edición. Los campos vacíos no se envían al servidor.
                    </p>
                {:else}
                    <p class="rounded-lg border border-slate-200 bg-slate-50 px-3 py-2 text-xs text-slate-600">
                        Los campos vacíos no se envían al servidor. Los campos vacíos se guardan
                        como nulos.
                    </p>
                {/if}

                {#each SECCIONES_FUD as seccion (seccion.id)}
                    <section
                        id={`fud-seccion-${seccion.id}`}
                        class={seccion.id === 'solicitante'
                            ? 'scroll-mt-14'
                            : 'scroll-mt-14 rounded-xl border border-slate-200 bg-white p-4 sm:p-5'}
                    >
                        {#if seccion.id !== 'solicitante'}
                            <header class="mb-3">
                                <h3 class="text-sm font-semibold text-slate-800">{seccion.titulo}</h3>
                                {#if seccion.descripcion}
                                    <p class="mt-0.5 text-xs text-slate-500">{seccion.descripcion}</p>
                                {/if}
                            </header>
                        {/if}
                        {#if seccion.id === 'victima'}
                            <div
                                class="mb-3 flex flex-wrap items-center gap-2 rounded-lg border border-dashed px-3 py-2 transition-colors {curpPdfCargando
                                    ? 'border-institucional-300 bg-institucional-50/60'
                                    : 'border-slate-300 bg-slate-50'}"
                                aria-busy={curpPdfCargando}
                            >
                                <input
                                    class="hidden"
                                    type="file"
                                    accept="application/pdf,.pdf"
                                    onchange={cargarCurpPdf}
                                    bind:this={archivoCurpInput}
                                />
                                <button
                                    class="btn-secundario px-3 py-1.5 text-xs"
                                    type="button"
                                    disabled={curpPdfCargando}
                                    onclick={() => archivoCurpInput?.click()}
                                >
                                    {#if curpPdfCargando}
                                        <Icono
                                            nombre="sincronizar"
                                            clase="h-3.5 w-3.5 animate-spin"
                                        />
                                    {:else}
                                        <Icono nombre="subir" clase="h-3.5 w-3.5" />
                                    {/if}
                                    {curpPdfCargando ? 'Leyendo CURP…' : 'Subir PDF de CURP'}
                                </button>
                                <span class="text-xs text-slate-500">
                                    Llena nombre, apellidos, fecha de nacimiento y CURP de la víctima.
                                </span>
                                {#if curpPdfCargando}
                                    <span
                                        class="inline-flex items-center gap-1.5 text-xs font-medium text-institucional-700"
                                        role="status"
                                        aria-live="polite"
                                    >
                                        <span class="relative flex h-2 w-2" aria-hidden="true">
                                            <span
                                                class="absolute inline-flex h-full w-full animate-ping rounded-full bg-institucional-500 opacity-75"
                                            ></span>
                                            <span
                                                class="relative inline-flex h-2 w-2 rounded-full bg-institucional-600"
                                            ></span>
                                        </span>
                                        Extrayendo datos de la CURP…
                                    </span>
                                    <div
                                        class="h-1 w-full overflow-hidden rounded-full bg-institucional-100"
                                        aria-hidden="true"
                                    >
                                        <div
                                            class="h-full w-1/2 animate-pulse rounded-full bg-institucional-500"
                                        ></div>
                                    </div>
                                {/if}
                                {#if curpPdfError}
                                    <p class="w-full text-xs text-rose-600" role="alert">
                                        {curpPdfError}
                                    </p>
                                {/if}
                            </div>
                        {/if}
                        {#if seccion.id === 'solicitante'}
                            <div class="space-y-4">
                                <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                                    {#each ['solicitante', 'cargo', 'dependencia', 'parentesco'] as clave (clave)}
                                        {@const campo = seccion.campos.find((item) => item.clave === clave)}
                                        {#if campo}
                                            <label class="block text-sm">
                                                <span class="mb-1 block text-xs font-medium text-slate-600">
                                                    {campo.etiqueta}
                                                </span>
                                                {#if campo.tipo === 'select'}
                                                    <select
                                                        class="campo"
                                                        bind:value={formFud[campo.clave]}
                                                    >
                                                        <option value="">
                                                            {campo.placeholder ?? 'Sin especificar'}
                                                        </option>
                                                        {#each campo.opciones ?? [] as opcion}
                                                            <option value={opcion.valor}>
                                                                {opcion.etiqueta}
                                                            </option>
                                                        {/each}
                                                        {#if formFud[campo.clave] &&
                                                        !(campo.opciones ?? []).some(
                                                            (opcion) =>
                                                                opcion.valor === formFud[campo.clave]
                                                        )}
                                                            <option value={formFud[campo.clave]}>
                                                                {formFud[campo.clave]}
                                                            </option>
                                                        {/if}
                                                    </select>
                                                {:else}
                                                    <input
                                                        class="campo"
                                                        type="text"
                                                        autocomplete="off"
                                                        placeholder={campo.placeholder ?? ''}
                                                        bind:value={formFud[campo.clave]}
                                                    />
                                                {/if}
                                            </label>
                                        {/if}
                                    {/each}
                                </div>
                                <div class="rounded-xl border border-slate-200 bg-white">
                                    <header class="border-b border-slate-200 px-4 py-3">
                                        <h4 class="text-sm font-semibold text-slate-800">Familiar</h4>
                                    </header>
                                    <div class="grid gap-3 p-4 sm:grid-cols-2 lg:grid-cols-4">
                                        {#each ['nombre_solicitante', 'apellido1_solicitante', 'apellido2_solicitante', 'correo_solicitante', 'movil_solicitante', 'fijo_solicitante', 'CURP_solicitante', 'otro_solicitante'] as clave (clave)}
                                            {@const campo = seccion.campos.find((item) => item.clave === clave)}
                                            {#if campo}
                                                <label class="block text-sm">
                                                    <span class="mb-1 block text-xs font-medium text-slate-600">
                                                        {campo.etiqueta}
                                                    </span>
                                                    <input
                                                        class="campo"
                                                        type="text"
                                                        autocomplete="off"
                                                        bind:value={formFud[campo.clave]}
                                                    />
                                                </label>
                                            {/if}
                                        {/each}
                                    </div>
                                </div>
                            </div>
                        {:else}
                        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                            {#each seccion.campos as campo (campo.clave)}
                                {@const soloLectura =
                                    campo.clave === 'unico' && editandoFudId !== null}
                                <label class="block text-sm {campo.ancho ?? ''}">
                                    <span class="mb-1 block text-xs font-medium text-slate-600">
                                        {campo.etiqueta}
                                    </span>
                                    {#if campo.tipo === 'area'}
                                        <textarea
                                            class="campo min-h-24 resize-y {soloLectura
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            placeholder={campo.placeholder ?? ''}
                                            readonly={soloLectura}
                                            bind:value={formFud[campo.clave]}
                                        ></textarea>
                                    {:else if campo.tipo === 'fecha'}
                                        <input
                                            class="campo {soloLectura
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            type="date"
                                            readonly={soloLectura}
                                            bind:value={formFud[campo.clave]}
                                        />
                                    {:else if campo.tipo === 'sexo'}
                                        <select
                                            class="campo {soloLectura
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            disabled={soloLectura}
                                            bind:value={formFud[campo.clave]}
                                        >
                                            <option value="">Sin especificar</option>
                                            <option value="Hombre">Hombre</option>
                                            <option value="Mujer">Mujer</option>
                                            {#if formFud[campo.clave] &&
                                            formFud[campo.clave] !== 'Hombre' &&
                                            formFud[campo.clave] !== 'Mujer'}
                                                <option value={formFud[campo.clave]}>
                                                    {formFud[campo.clave]}
                                                </option>
                                            {/if}
                                        </select>
                                    {:else if campo.tipo === 'si_no'}
                                        <select
                                            class="campo {soloLectura
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            disabled={soloLectura}
                                            bind:value={formFud[campo.clave]}
                                        >
                                            <option value="">Sin especificar</option>
                                            <option value="si">Sí</option>
                                            <option value="no">No</option>
                                            {#if formFud[campo.clave] &&
                                            formFud[campo.clave] !== 'si' &&
                                            formFud[campo.clave] !== 'no'}
                                                <option value={formFud[campo.clave]}>
                                                    {formFud[campo.clave]}
                                                </option>
                                            {/if}
                                        </select>
                                    {:else if campo.tipo === 'select'}
                                        <select
                                            class="campo {soloLectura
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            disabled={soloLectura}
                                            bind:value={formFud[campo.clave]}
                                        >
                                            <option value="">Sin especificar</option>
                                            {#each campo.opciones ?? [] as opcion}
                                                <option value={opcion.valor}>{opcion.etiqueta}</option>
                                            {/each}
                                            {#if formFud[campo.clave] &&
                                            !(campo.opciones ?? []).some(
                                                (opcion) => opcion.valor === formFud[campo.clave]
                                            )}
                                                <option value={formFud[campo.clave]}>
                                                    {formFud[campo.clave]}
                                                </option>
                                            {/if}
                                        </select>
                                    {:else}
                                        <input
                                            class="campo {soloLectura
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            type="text"
                                            autocomplete="off"
                                            placeholder={campo.placeholder ?? ''}
                                            readonly={soloLectura}
                                            bind:value={formFud[campo.clave]}
                                        />
                                    {/if}
                                </label>
                            {/each}
                        </div>
                        {/if}
                    </section>
                {/each}

                <section
                    id="fud-seccion-dano-medico"
                    class="scroll-mt-14 rounded-xl border border-slate-200 bg-white p-4 sm:p-5"
                >
                    <header class="mb-3">
                        <h3 class="text-sm font-semibold text-slate-800">Daño médico</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Servicio médico con el que cuenta la víctima.
                        </p>
                    </header>
                    {#if serviciosMedicos.invalido}
                        <p
                            class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700"
                            role="alert"
                        >
                            El valor de Daño médico no es un objeto JSON válido.
                        </p>
                    {:else}
                        <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                            {#each SERVICIOS_MEDICOS as servicio (servicio.clave)}
                                <label
                                    class="flex cursor-pointer items-center gap-2 rounded-lg border border-slate-200 px-3 py-2 text-sm text-slate-700 transition hover:bg-slate-50"
                                >
                                    <input
                                        class="h-4 w-4 rounded border-slate-300 accent-institucional-600"
                                        type="checkbox"
                                        checked={serviciosMedicos.seleccionados.has(servicio.clave)}
                                        onchange={() => alternarServicioMedico(servicio.clave)}
                                    />
                                    <span>{servicio.etiqueta}</span>
                                </label>
                            {/each}
                        </div>
                    {/if}
                </section>

                {#each DANOS_FORM as dano (dano.campo)}
                    <section
                        id={`fud-seccion-${dano.id}`}
                        class="scroll-mt-14 space-y-4 rounded-xl border border-slate-200 bg-white p-4 sm:p-5"
                    >
                        <header>
                            <h3 class="text-sm font-semibold text-slate-800">{dano.titulo}</h3>
                            <p class="mt-0.5 text-xs text-slate-500">{dano.descripcion}</p>
                        </header>
                        {#if danosJson[dano.campo].invalido}
                            <p
                                class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700"
                                role="alert"
                            >
                                El valor de {dano.titulo} no es un objeto JSON válido.
                            </p>
                        {:else}
                            <div class="space-y-4">
                                <div class="space-y-3">
                                    <label
                                        class="flex w-fit cursor-pointer items-center gap-2 rounded-lg border border-slate-200 px-3 py-2 text-sm font-medium text-slate-700 transition hover:bg-slate-50"
                                    >
                                        <input
                                            class="h-4 w-4 rounded border-slate-300 accent-institucional-600"
                                            type="checkbox"
                                            checked={danosJson[dano.campo].seleccionados.has(
                                                dano.opcionPrincipal.clave
                                            )}
                                            onchange={() =>
                                                alternarOpcionDano(
                                                    dano.campo,
                                                    dano.opcionPrincipal.clave
                                                )}
                                        />
                                        <span>{dano.opcionPrincipal.etiqueta}</span>
                                    </label>
                                    <label class="block">
                                        <span class="mb-1 block text-xs font-medium text-slate-600">
                                            Descripción
                                        </span>
                                        <textarea
                                            class="campo min-h-[70px]"
                                            rows="2"
                                            value={danosJson[dano.campo].descripcion}
                                            oninput={(evento) =>
                                                manejarDescripcionDano(dano.campo, evento)}
                                        ></textarea>
                                    </label>
                                </div>
                                {#each dano.grupos as grupo}
                                    <div>
                                        {#if grupo.titulo}
                                            <h4 class="mb-1.5 text-xs font-medium text-slate-500">
                                                {grupo.titulo}
                                            </h4>
                                        {/if}
                                        <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                                            {#each grupo.opciones as opcion (opcion.clave)}
                                                <label
                                                    class="flex cursor-pointer items-center gap-2 rounded-lg border border-slate-200 px-3 py-2 text-sm text-slate-700 transition hover:bg-slate-50"
                                                >
                                                    <input
                                                        class="h-4 w-4 rounded border-slate-300 accent-institucional-600"
                                                        type="checkbox"
                                                        checked={danosJson[
                                                            dano.campo
                                                        ].seleccionados.has(opcion.clave)}
                                                        onchange={() =>
                                                            alternarOpcionDano(
                                                                dano.campo,
                                                                opcion.clave
                                                            )}
                                                    />
                                                    <span>{opcion.etiqueta}</span>
                                                </label>
                                            {/each}
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        {/if}
                    </section>
                {/each}

                <section
                    id="fud-seccion-agresor"
                    class="scroll-mt-14 space-y-4 rounded-xl border border-slate-200 bg-white p-4 sm:p-5"
                >
                    <header>
                        <h3 class="text-sm font-semibold text-slate-800">Agresor</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Identificación, domicilio y datos complementarios del agresor.
                        </p>
                    </header>
                    {#if errorJsonCampo(jsonForm.agresor)}
                        <p
                            class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700"
                            role="alert"
                        >
                            El valor de Agresor no es un objeto JSON válido.
                        </p>
                    {:else}
                        {#each SECCIONES_AGRESOR as sub (sub.titulo)}
                            <div class="space-y-3 border-t border-slate-100 pt-4 first:border-t-0 first:pt-0">
                                <h4 class="text-xs font-semibold text-slate-500">{sub.titulo}</h4>
                                <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                                    {#each sub.campos as campo (campo.ruta.join('.'))}
                                        {@render campoJsonConfig('agresor', campo, true)}
                                    {/each}
                                </div>
                            </div>
                        {/each}
                    {/if}
                </section>

                <section
                    id="fud-seccion-grupos"
                    class="scroll-mt-14 space-y-4 rounded-xl border border-slate-200 bg-white p-4 sm:p-5"
                >
                    <header>
                        <h3 class="text-sm font-semibold text-slate-800">Grupos</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Características y condiciones de vulnerabilidad.
                        </p>
                    </header>
                    {#if errorJsonCampo(jsonForm.grupos)}
                        <p
                            class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700"
                            role="alert"
                        >
                            El valor de Grupos no es un objeto JSON válido.
                        </p>
                    {:else}
                        {#each SECCIONES_GRUPOS as sub (sub.titulo)}
                            <div
                                class="grid gap-3 border-t border-slate-100 pt-4 first:border-t-0 first:pt-0 md:grid-cols-[minmax(10rem,0.28fr)_minmax(0,1fr)] md:gap-6"
                            >
                                <h4 class="text-xs font-semibold text-slate-700 md:pt-4">{sub.titulo}</h4>
                                <div class="rounded-lg border border-slate-200 bg-white p-3 sm:p-4">
                                    {#if sub.titulo === 'Niña, niño o adolescente'}
                                        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                                            {@render campoJsonConfig('grupos', sub.campos[0], false)}
                                            {@render campoJsonConfig('grupos', sub.campos[1], false)}
                                            {@render campoJsonConfig('grupos', sub.campos[2], false)}
                                            <div class="sm:col-span-2 lg:col-span-3">
                                                {@render campoJsonConfig('grupos', sub.campos[3], false)}
                                            </div>
                                        </div>
                                    {:else if sub.titulo === 'Violencia contra las mujeres'}
                                        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                                            {@render campoJsonConfig('grupos', sub.campos[0], false)}
                                            <div class="sm:col-span-1 lg:col-span-2">
                                                {@render campoJsonConfig('grupos', sub.campos[1], false)}
                                            </div>
                                        </div>
                                    {:else if sub.titulo === 'Persona adulta mayor'}
                                        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                                            {@render campoJsonConfig('grupos', sub.campos[0], false)}
                                            {@render campoJsonConfig('grupos', sub.campos[1], false)}
                                            {@render campoJsonConfig('grupos', sub.campos[2], false)}
                                            <div class="sm:col-span-2 lg:col-span-3">
                                                {@render campoJsonConfig('grupos', sub.campos[3], false)}
                                            </div>
                                        </div>
                                    {:else if sub.titulo === 'Persona migrante'}
                                        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                                            {@render campoJsonConfig('grupos', sub.campos[0], false)}
                                            {@render campoJsonConfig('grupos', sub.campos[1], false)}
                                            {@render campoJsonConfig('grupos', sub.campos[2], false)}
                                            {@render campoJsonConfig('grupos', sub.campos[3], false)}
                                            <div class="sm:col-span-1 lg:col-span-2">
                                                {@render campoJsonConfig('grupos', sub.campos[4], false)}
                                            </div>
                                        </div>
                                    {:else}
                                        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                                            {#each sub.campos as campo (campo.ruta.join('.'))}
                                                {@render campoJsonConfig('grupos', campo, campo.tipo === 'textarea')}
                                            {/each}
                                        </div>
                                    {/if}
                                </div>
                            </div>
                        {/each}
                    {/if}
                </section>

                <section
                    id="fud-seccion-familia"
                    class="scroll-mt-14 space-y-4 rounded-xl border border-slate-200 bg-white p-4 sm:p-5"
                >
                    <header>
                        <h3 class="text-sm font-semibold text-slate-800">Familia</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Integrantes y observaciones generales.
                        </p>
                    </header>
                    {#if errorJsonCampo(jsonForm.familia)}
                        <p
                            class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700"
                            role="alert"
                        >
                            El valor de Familia no es un objeto JSON válido.
                        </p>
                    {:else}
                        <div class="space-y-3">
                            {#each leerListaJson('familia', ['familia']) as fila, indice}
                                <div class="space-y-3 rounded-lg border border-slate-200 p-3">
                                    <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                                        {#each COLUMNAS_FAMILIA as columna (columna.clave)}
                                            <label class="block">
                                                <span class="mb-1 block text-xs font-medium text-slate-600">
                                                    {columna.etiqueta}
                                                </span>
                                                <input
                                                    class="campo"
                                                    value={textoJsonValor(fila[columna.clave])}
                                                    oninput={(evento) =>
                                                        actualizarCeldaLista(
                                                            'familia',
                                                            ['familia'],
                                                            indice,
                                                            columna.clave,
                                                            textoEvento(evento)
                                                        )}
                                                />
                                            </label>
                                        {/each}
                                    </div>
                                    <div class="flex justify-end">
                                        <button
                                            class="btn-secundario px-2.5 py-1 text-xs"
                                            type="button"
                                            onclick={() =>
                                                eliminarFilaLista('familia', ['familia'], indice)}
                                        >
                                            Quitar
                                        </button>
                                    </div>
                                </div>
                            {/each}
                            <button
                                class="btn-secundario px-3 py-1.5 text-xs"
                                type="button"
                                onclick={() =>
                                    agregarFilaLista('familia', ['familia'], {
                                        nom: '',
                                        par: '',
                                        edad: '',
                                        esco: '',
                                        ocup: '',
                                        expe: ''
                                    })}
                            >
                                Agregar familiar
                            </button>
                            <label class="block">
                                <span class="mb-1 block text-xs font-medium text-slate-600">
                                    Observaciones generales
                                </span>
                                <textarea
                                    class="campo min-h-[70px]"
                                    rows="2"
                                    value={textoJsonValor(leerValorJson('familia', ['obserb']))}
                                    oninput={(evento) =>
                                        actualizarTextoJson('familia', ['obserb'], evento)}
                                ></textarea>
                            </label>
                        </div>
                    {/if}
                </section>

                <section
                    id="fud-seccion-redescontex"
                    class="scroll-mt-14 space-y-4 rounded-xl border border-slate-200 bg-white p-4 sm:p-5"
                >
                    <header>
                        <h3 class="text-sm font-semibold text-slate-800">Redes de contexto</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Redes de apoyo y observaciones generales.
                        </p>
                    </header>
                    {#if errorJsonCampo(jsonForm.redescontex)}
                        <p
                            class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700"
                            role="alert"
                        >
                            El valor de Redes de contexto no es un objeto JSON válido.
                        </p>
                    {:else}
                        <div class="space-y-3">
                            {#each leerListaRedes() as fila, indice}
                                <div class="space-y-3 rounded-lg border border-slate-200 p-3">
                                    <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                                        {#each COLUMNAS_REDES as columna (columna.clave)}
                                            <label class="block">
                                                <span class="mb-1 block text-xs font-medium text-slate-600">
                                                    {columna.etiqueta}
                                                </span>
                                                <input
                                                    class="campo"
                                                    value={textoJsonValor(fila[columna.clave])}
                                                    oninput={(evento) =>
                                                        actualizarCeldaRedes(
                                                            indice,
                                                            columna.clave,
                                                            textoEvento(evento)
                                                        )}
                                                />
                                            </label>
                                        {/each}
                                    </div>
                                    <div class="flex justify-end">
                                        <button
                                            class="btn-secundario px-2.5 py-1 text-xs"
                                            type="button"
                                            onclick={() => quitarRed(indice)}
                                        >
                                            Quitar
                                        </button>
                                    </div>
                                </div>
                            {/each}
                            <button
                                class="btn-secundario px-3 py-1.5 text-xs"
                                type="button"
                                onclick={agregarRed}
                            >
                                Agregar red de apoyo
                            </button>
                            <label class="block">
                                <span class="mb-1 block text-xs font-medium text-slate-600">
                                    Observaciones generales
                                </span>
                                <textarea
                                    class="campo min-h-[70px]"
                                    rows="2"
                                    value={textoJsonValor(
                                        leerValorJson('redescontex', ['obsgene'])
                                    )}
                                    oninput={(evento) =>
                                        actualizarTextoJson('redescontex', ['obsgene'], evento)}
                                ></textarea>
                            </label>
                        </div>
                    {/if}
                </section>

                <section
                    id="fud-seccion-contexto"
                    class="scroll-mt-14 space-y-4 rounded-xl border border-slate-200 bg-white p-4 sm:p-5"
                >
                    <header>
                        <h3 class="text-sm font-semibold text-slate-800">Contexto</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Situación económica, vivienda, consumo y orientación legal.
                        </p>
                    </header>
                    {#if errorJsonCampo(jsonForm.contexto)}
                        <p
                            class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700"
                            role="alert"
                        >
                            El valor de Contexto no es un objeto JSON válido.
                        </p>
                    {:else}
                        {#each SECCIONES_CONTEXTO as sub (sub.titulo)}
                            <div class="space-y-3 border-t border-slate-100 pt-4 first:border-t-0 first:pt-0">
                                <h4 class="text-xs font-semibold text-slate-500">{sub.titulo}</h4>
                                {#if sub.titulo === 'Vivienda'}
                                    <div class="space-y-3">
                                        {@render campoParContexto('Tipo', sub.campos[0], sub.campos[1])}
                                        {@render campoParContexto('Tenencia', sub.campos[2], sub.campos[3])}
                                        {@render campoParContexto('Servicios', sub.campos[4], sub.campos[5])}
                                    </div>
                                {:else if sub.titulo === 'Construcción'}
                                    <div class="space-y-3">
                                        {@render campoParContexto('Techo', sub.campos[0], sub.campos[1])}
                                        {@render campoParContexto('Piso', sub.campos[2], sub.campos[3])}
                                        {@render campoParContexto('Paredes', sub.campos[4], sub.campos[5])}
                                        <div class="rounded-lg border border-slate-200 p-3">
                                            <h5 class="mb-2 text-xs font-semibold text-slate-600">Otros</h5>
                                            <div class="grid gap-3 sm:grid-cols-2">
                                                {@render campoJsonConfig('contexto', sub.campos[6], false)}
                                                {@render campoJsonConfig('contexto', sub.campos[7], false)}
                                                {@render campoJsonConfig('contexto', sub.campos[8], false)}
                                            </div>
                                        </div>
                                    </div>
                                {:else if sub.titulo === 'Mobiliario'}
                                    <div class="rounded-lg border border-slate-200 p-3">
                                        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-5">
                                            {#each sub.campos as campo (campo.ruta.join('.'))}
                                                {@render campoJsonConfig('contexto', campo, false)}
                                            {/each}
                                        </div>
                                    </div>
                                {:else}
                                    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                                        {#each sub.campos as campo (campo.ruta.join('.'))}
                                            {@render campoJsonConfig('contexto', campo, true)}
                                        {/each}
                                    </div>
                                {/if}
                                {#if sub.campos.some((campo) => campo.ruta[0] === 'opc1')}
                                    <div class="space-y-4 rounded-lg border border-slate-200 p-3">
                                        <div class="space-y-2">
                                            <div class="flex items-center justify-between gap-2">
                                                <h5 class="text-xs font-semibold text-slate-600">
                                                    Ingresos mensuales
                                                </h5>
                                                <button
                                                    class="btn-secundario px-2.5 py-1 text-xs"
                                                    type="button"
                                                    onclick={() =>
                                                        agregarFilaLista(
                                                            'contexto',
                                                            ['IngresosMensuales'],
                                                            {
                                                                fuente: '',
                                                                fuente_cantidad: '',
                                                                fuente_obs: ''
                                                            }
                                                        )}
                                                >
                                                    Agregar ingreso
                                                </button>
                                            </div>
                                            {#each leerListaJson('contexto', ['IngresosMensuales']) as fila, indice}
                                                <div class="grid gap-2 sm:grid-cols-3">
                                                    <input
                                                        class="campo"
                                                        placeholder="Fuente"
                                                        aria-label="Fuente de ingreso"
                                                        value={textoJsonValor(fila.fuente)}
                                                        oninput={(evento) =>
                                                            actualizarCeldaLista(
                                                                'contexto',
                                                                ['IngresosMensuales'],
                                                                indice,
                                                                'fuente',
                                                                textoEvento(evento)
                                                            )}
                                                    />
                                                    <input
                                                        class="campo"
                                                        type="number"
                                                        min="0"
                                                        placeholder="Cantidad"
                                                        aria-label="Cantidad de ingreso"
                                                        value={textoJsonValor(fila.fuente_cantidad)}
                                                        oninput={(evento) =>
                                                            actualizarCeldaLista(
                                                                'contexto',
                                                                ['IngresosMensuales'],
                                                                indice,
                                                                'fuente_cantidad',
                                                                textoEvento(evento)
                                                            )}
                                                    />
                                                    <input
                                                        class="campo"
                                                        placeholder="Observaciones"
                                                        aria-label="Observaciones de ingreso"
                                                        value={textoJsonValor(fila.fuente_obs)}
                                                        oninput={(evento) =>
                                                            actualizarCeldaLista(
                                                                'contexto',
                                                                ['IngresosMensuales'],
                                                                indice,
                                                                'fuente_obs',
                                                                textoEvento(evento)
                                                            )}
                                                    />
                                                    <div class="flex justify-end sm:col-span-3">
                                                        <button
                                                            class="btn-secundario px-2.5 py-1 text-xs"
                                                            type="button"
                                                            onclick={() =>
                                                                eliminarFilaLista(
                                                                    'contexto',
                                                                    ['IngresosMensuales'],
                                                                    indice
                                                                )}
                                                        >
                                                            Quitar
                                                        </button>
                                                    </div>
                                                </div>
                                            {/each}
                                        </div>
                                        <div class="space-y-2 border-t border-slate-100 pt-3">
                                            <div class="flex items-center justify-between gap-2">
                                                <h5 class="text-xs font-semibold text-slate-600">
                                                    Egresos mensuales
                                                </h5>
                                                {#if leerListaJson('contexto', ['EgresosMensuales']).length === 0}
                                                    <button
                                                        class="btn-secundario px-2.5 py-1 text-xs"
                                                        type="button"
                                                        onclick={inicializarEgresos}
                                                    >
                                                        Usar gastos base
                                                    </button>
                                                {/if}
                                            </div>
                                            {#each leerListaJson('contexto', ['EgresosMensuales']) as fila, indice}
                                                <div class="grid gap-2 sm:grid-cols-3">
                                                    <input
                                                        class="campo bg-slate-50 text-slate-500"
                                                        readonly
                                                        aria-label="Fuente de egreso"
                                                        value={textoJsonValor(fila.fuente)}
                                                    />
                                                    <input
                                                        class="campo"
                                                        type="number"
                                                        min="0"
                                                        placeholder="Cantidad"
                                                        aria-label={`Cantidad de egreso ${textoJsonValor(fila.fuente)}`}
                                                        value={textoJsonValor(fila.fuente_cantidad)}
                                                        oninput={(evento) =>
                                                            actualizarCeldaLista(
                                                                'contexto',
                                                                ['EgresosMensuales'],
                                                                indice,
                                                                'fuente_cantidad',
                                                                textoEvento(evento)
                                                            )}
                                                    />
                                                    <input
                                                        class="campo"
                                                        placeholder="Observaciones"
                                                        aria-label={`Observaciones de egreso ${textoJsonValor(fila.fuente)}`}
                                                        value={textoJsonValor(fila.fuente_obs)}
                                                        oninput={(evento) =>
                                                            actualizarCeldaLista(
                                                                'contexto',
                                                                ['EgresosMensuales'],
                                                                indice,
                                                                'fuente_obs',
                                                                textoEvento(evento)
                                                            )}
                                                    />
                                                </div>
                                            {/each}
                                        </div>
                                    </div>
                                {/if}
                            </div>
                        {/each}
                    {/if}
                </section>

                <section
                    id="fud-seccion-plan_indi"
                    class="scroll-mt-14 space-y-4 rounded-xl border border-slate-200 bg-white p-4 sm:p-5"
                >
                    <header>
                        <h3 class="text-sm font-semibold text-slate-800">Plan individual</h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Plan individualizado por ámbito de atención.
                        </p>
                    </header>
                    {#if errorJsonCampo(jsonForm.plan_indi)}
                        <p
                            class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700"
                            role="alert"
                        >
                            El valor de Plan individual no es un arreglo JSON válido.
                        </p>
                    {:else if leerPlanIndividual().filas.length === 0}
                        <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-dashed border-slate-200 bg-slate-50/40 p-4">
                            <p class="text-sm text-slate-500">Sin plan individual capturado.</p>
                            <button
                                class="btn-secundario px-3 py-1.5 text-xs"
                                type="button"
                                onclick={inicializarPlanIndividual}
                            >
                                Inicializar plan individual
                            </button>
                        </div>
                    {:else}
                        <div class="space-y-3">
                            {#each leerPlanIndividual().filas as fila, indice}
                                <div class="space-y-3 rounded-lg border border-slate-200 p-3">
                                    <p class="text-xs font-semibold uppercase tracking-wide text-slate-500">
                                        {textoJsonValor(fila.ambito) || `Ámbito ${indice + 1}`}
                                    </p>
                                    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                                        {#each CAMPOS_PLAN as campo (campo.clave)}
                                            <label class="block">
                                                <span class="mb-1 block text-xs font-medium text-slate-600">
                                                    {campo.etiqueta}
                                                </span>
                                                <input
                                                    class="campo"
                                                    value={textoJsonValor(fila[campo.clave])}
                                                    oninput={(evento) =>
                                                        actualizarCeldaPlan(
                                                            indice,
                                                            campo.clave,
                                                            textoEvento(evento)
                                                        )}
                                                />
                                            </label>
                                        {/each}
                                    </div>
                                </div>
                            {/each}
                        </div>
                    {/if}
                </section>

                {#if errorFormularioFud}
                    <p
                        class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700"
                        role="alert"
                    >
                        {errorFormularioFud}
                    </p>
                {/if}

                <div
                    class="sticky bottom-0 z-10 flex flex-col-reverse gap-2 rounded-xl border border-slate-200 bg-white px-4 py-3 shadow-sm sm:flex-row sm:items-center sm:justify-between"
                >
                    <p class="text-xs text-slate-500">
                        {editandoFudId !== null
                            ? 'Los cambios se aplican solo a los campos capturados.'
                            : 'Revise la información antes de crear el FUD.'}
                    </p>
                    <div class="flex flex-col-reverse gap-2 sm:flex-row sm:items-center">
                        <button
                            class="btn-secundario"
                            type="button"
                            onclick={cerrarModalFud}
                            disabled={guardandoFud}
                        >
                            Cancelar
                        </button>
                        <button class="btn-primario" type="submit" disabled={guardandoFud}>
                            {guardandoFud
                                ? 'Guardando…'
                                : editandoFudId !== null
                                  ? 'Guardar cambios'
                                  : 'Crear FUD'}
                        </button>
                    </div>
                </div>
            </form>
        {/if}
    </div>
{/if}

<!-- Modal de documentos del FUD -->
{#if modalDocs}
    <Modal
        titulo={`Documentos · FUD ${docsFud?.unico || (docsFud ? `#${docsFud.id}` : '')}`}
        ancho={80}
        lateral
        oncerrar={cerrarDocs}
    >
        <div class="space-y-4">
            <div class="flex flex-wrap items-center gap-2 text-xs">
                <span
                    class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-slate-50 px-2.5 py-1.5"
                >
                    <span class="text-slate-500">Único</span>
                    <strong class="font-mono font-semibold text-slate-800">
                        {docsFud?.unico || '—'}
                    </strong>
                </span>
                <span
                    class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-slate-50 px-2.5 py-1.5"
                >
                    <span class="text-slate-500">Folio FUD</span>
                    <strong class="font-mono font-semibold text-slate-800">
                        {docsFud?.folioFUD || '—'}
                    </strong>
                </span>
                <span
                    class="ml-auto inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-2.5 py-1.5 text-slate-600"
                >
                    <strong class="font-semibold tabular-nums text-slate-800">
                        {documentos.length}
                    </strong>
                    documento{documentos.length === 1 ? '' : 's'}
                    {#if docsConArchivo > 0}
                        <span class="text-slate-400" aria-hidden="true">·</span>
                        <span>{docsConArchivo} con archivo</span>
                    {/if}
                </span>
            </div>

            <div class="flex items-center justify-between gap-2">
                <h3 class="text-sm font-semibold text-slate-800">
                    Documentos registrados
                    {#if docsCargando && documentos.length > 0}
                        <span class="ml-1 text-xs font-normal text-slate-500">Actualizando…</span>
                    {/if}
                </h3>
                <BotonIcono
                    nombre="actualizar"
                    etiqueta="Actualizar documentos"
                    chico
                    disabled={docsCargando}
                    onclick={() => cargarDocumentos()}
                />
            </div>

            {#if docsError}
                <div
                    class="flex items-start gap-2 rounded-lg border border-rose-200 bg-rose-50 px-3 py-2.5 text-sm text-rose-700"
                    role="alert"
                >
                    <Icono nombre="alerta" clase="mt-0.5 h-4 w-4 shrink-0" />
                    <div class="min-w-0">
                        <p class="break-words">
                            No se pudieron cargar los documentos: {docsError}
                        </p>
                        <button
                            class="mt-1 text-xs font-medium underline underline-offset-2"
                            type="button"
                            onclick={() => cargarDocumentos()}
                        >
                            Reintentar
                        </button>
                    </div>
                </div>
            {/if}

            {#if errorAccionDoc}
                <div
                    class="flex items-start justify-between gap-2 rounded-lg border border-rose-200 bg-rose-50 px-3 py-2.5 text-sm text-rose-700"
                    role="alert"
                >
                    <div class="flex min-w-0 items-start gap-2">
                        <Icono nombre="alerta" clase="mt-0.5 h-4 w-4 shrink-0" />
                        <p class="break-words">{errorAccionDoc}</p>
                    </div>
                    <button
                        class="boton-icono h-6 w-6 shrink-0 text-rose-600 hover:bg-rose-100 hover:text-rose-700"
                        type="button"
                        aria-label="Cerrar aviso"
                        title="Cerrar aviso"
                        onclick={() => (errorAccionDoc = '')}
                    >
                        <Icono nombre="cerrar" clase="h-3.5 w-3.5" />
                    </button>
                </div>
            {/if}

            {#if docsCargando && documentos.length === 0}
                <div class="space-y-2" aria-hidden="true">
                    {#each Array(3) as _doc}
                        <div class="h-16 animate-pulse rounded-xl bg-slate-100"></div>
                    {/each}
                </div>
                <p class="sr-only" role="status">Cargando documentos…</p>
            {:else if documentos.length === 0 && !docsError}
                <div
                    class="rounded-xl border border-dashed border-slate-300 bg-slate-50/40 px-4 py-8 text-center"
                >
                    <span
                        class="mx-auto flex h-10 w-10 items-center justify-center rounded-full bg-white text-slate-400 ring-1 ring-slate-200"
                        aria-hidden="true"
                    >
                        <Icono nombre="documento" clase="h-5 w-5" />
                    </span>
                    <p class="mt-2 text-sm font-medium text-slate-700">
                        Este FUD no tiene documentos registrados
                    </p>
                    <p class="mt-1 text-xs text-slate-500">
                        {app.permiso('fud_documentos:crear')
                            ? 'Agrega archivos con el formulario de abajo.'
                            : 'No tiene permiso para agregar documentos.'}
                    </p>
                </div>
            {:else if documentos.length > 0}
                <ul
                    class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3 {docsCargando
                        ? 'opacity-70'
                        : ''}"
                    aria-label="Documentos del FUD"
                >
                    {#each documentos as documento (documento.id)}
                        {@const titulo = tituloDocumento(documento)}
                        {@const archivoNombre = nombreArchivoDocumento(documento)}
                        {@const previsualizable =
                            documento.tiene_archivo === true &&
                            documento.previsualizable === true}
                        <li
                            class="flex min-w-0 flex-col rounded-xl border border-slate-200 bg-white p-4 shadow-sm transition hover:border-slate-300 hover:shadow-md"
                        >
                            <div class="flex-1 space-y-3">
                                <div class="flex items-start gap-3">
                                    <span
                                        class="inline-flex h-11 w-11 shrink-0 items-center justify-center rounded-lg border {documento.tiene_archivo
                                            ? 'border-institucional-100 bg-institucional-50 text-institucional-700'
                                            : 'border-slate-200 bg-slate-50 text-slate-400'}"
                                        aria-hidden="true"
                                    >
                                        <Icono
                                            nombre={esImagen(documento.archivo_mime)
                                                ? 'imagen'
                                                : 'documento'}
                                            clase="h-5 w-5"
                                        />
                                    </span>
                                    <div class="min-w-0 flex-1">
                                        <p
                                            class="break-words text-sm font-semibold text-slate-800"
                                            title={titulo}
                                        >
                                            {titulo}
                                        </p>
                                        {#if archivoNombre && archivoNombre !== titulo}
                                            <p
                                                class="mt-0.5 break-all text-xs text-slate-500"
                                                title={archivoNombre}
                                            >
                                                {archivoNombre}
                                            </p>
                                        {/if}
                                        <p
                                            class="mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[11px] text-slate-500"
                                        >
                                            <time datetime={documento.created_at || undefined}>
                                                {formatearFechaHora(documento.created_at)}
                                            </time>
                                            {#if documento.archivo_tamano !== null &&
                                            documento.archivo_tamano !== undefined}
                                                <span aria-hidden="true">·</span>
                                                <span>{formatearTamano(documento.archivo_tamano)}</span>
                                            {/if}
                                            {#if documento.archivo_mime}
                                                <span aria-hidden="true">·</span>
                                                <span class="font-medium text-slate-600">
                                                    {etiquetaMime(documento.archivo_mime)}
                                                </span>
                                            {/if}
                                        </p>
                                    </div>
                                </div>
                                {#if documento.comentario}
                                    <p
                                        class="break-words rounded-lg bg-slate-50 px-3 py-2 text-xs leading-5 text-slate-700"
                                    >
                                        {documento.comentario}
                                    </p>
                                {/if}
                            </div>
                            <div
                                class="mt-3 flex items-center justify-between gap-2 border-t border-slate-100 pt-3"
                            >
                                <span
                                    class="inline-flex min-w-0 items-center gap-1.5 text-[11px] font-medium {previsualizable
                                        ? 'text-emerald-700'
                                        : documento.tiene_archivo
                                          ? 'text-slate-500'
                                          : 'text-amber-700'}"
                                >
                                    <span
                                        class="h-1.5 w-1.5 shrink-0 rounded-full {previsualizable
                                            ? 'bg-emerald-500'
                                            : documento.tiene_archivo
                                              ? 'bg-slate-400'
                                              : 'bg-amber-500'}"
                                        aria-hidden="true"
                                    ></span>
                                    <span class="truncate">
                                        {previsualizable
                                            ? 'Archivo disponible'
                                            : documento.tiene_archivo
                                              ? 'No previsualizable'
                                              : 'Sin archivo local'}
                                    </span>
                                </span>
                                <div class="flex shrink-0 items-center gap-1">
                                    {#if previsualizable}
                                        <button
                                            class="btn-secundario px-2.5 py-1.5 text-[11px]"
                                            type="button"
                                            disabled={vistaPreviaCargando !== null ||
                                                docGuardando ||
                                                docEliminando !== null}
                                            onclick={() => verDocumento(documento)}
                                            aria-label={`Ver documento ${archivoNombre || titulo}`}
                                            title="Abrir vista previa"
                                        >
                                            <Icono nombre="ojo" clase="h-3.5 w-3.5" />
                                            {vistaPreviaCargando === documento.id
                                                ? 'Abriendo…'
                                                : 'Vista previa'}
                                        </button>
                                    {/if}
                                    {#if app.permiso('fud_documentos:eliminar')}
                                        <BotonIcono
                                            nombre="eliminar"
                                            etiqueta={`Eliminar documento ${titulo}`}
                                            chico
                                            peligro
                                            disabled={docGuardando || docEliminando !== null}
                                            onclick={() => eliminarDocumento(documento)}
                                        />
                                    {/if}
                                </div>
                            </div>
                        </li>
                    {/each}
                </ul>
            {/if}

            {#if app.permiso('fud_documentos:crear')}
                <section
                    class="space-y-3 border-t border-slate-200 pt-4"
                    aria-labelledby="docs-agregar-titulo"
                >
                    <div>
                        <h3 id="docs-agregar-titulo" class="text-sm font-semibold text-slate-800">
                            Agregar documentos
                        </h3>
                        <p class="mt-0.5 text-xs text-slate-500">
                            Se asocian al FUD al subirlos. El nombre y la ruta del archivo se generan
                            automáticamente.
                        </p>
                    </div>

                    <form
                        class="space-y-3"
                        novalidate
                        onsubmit={(evento) => {
                            evento.preventDefault();
                            agregarDocumento();
                        }}
                    >
                        <div
                            class="rounded-xl border-2 border-dashed p-3 transition sm:p-4 {arrastrandoDocs
                                ? 'border-institucional-500 bg-institucional-50/70'
                                : 'border-slate-300 bg-slate-50/60'}"
                            role="group"
                            aria-label="Seleccionar archivos"
                            ondragover={alArrastrarSobreDocs}
                            ondragenter={alArrastrarSobreDocs}
                            ondragleave={alSalirArrastreDocs}
                            ondrop={soltarArchivosDocs}
                        >
                            <label
                                class="flex cursor-pointer flex-col items-center justify-center rounded-lg px-3 py-5 text-center transition focus-within:ring-2 focus-within:ring-institucional-500 focus-within:ring-offset-2 {docGuardando
                                    ? 'cursor-not-allowed opacity-60'
                                    : 'hover:bg-white/70'}"
                            >
                                <span
                                    class="flex h-10 w-10 items-center justify-center rounded-full bg-white text-institucional-600 shadow-sm ring-1 ring-slate-200"
                                    aria-hidden="true"
                                >
                                    <Icono nombre="subir" clase="h-5 w-5" />
                                </span>
                                <span class="mt-2 text-sm font-medium text-slate-700">
                                    {arrastrandoDocs
                                        ? 'Suelta los archivos aquí'
                                        : 'Arrastra archivos o haz clic para seleccionar'}
                                </span>
                                <span class="mt-1 text-xs text-slate-500">
                                    PDF, PNG, JPG, WEBP o GIF · hasta 10 MiB por archivo · varios a
                                    la vez
                                </span>
                                <input
                                    id="docs-input-archivos"
                                    class="sr-only"
                                    type="file"
                                    multiple
                                    accept={ACEPTAR_ARCHIVOS}
                                    disabled={docGuardando}
                                    onchange={seleccionarArchivos}
                                />
                            </label>

                            {#if archivosDoc.length > 0}
                                <div class="mt-3 rounded-lg border border-slate-200 bg-white">
                                    <div
                                        class="flex items-center justify-between gap-2 border-b border-slate-100 px-3 py-2"
                                    >
                                        <p class="text-xs font-medium text-slate-600">
                                            {archivosDoc.length} archivo{archivosDoc.length === 1
                                                ? ''
                                                : 's'} seleccionado{archivosDoc.length === 1
                                                ? ''
                                                : 's'}
                                            <span class="font-normal text-slate-500">
                                                · {formatearTamano(docTotalBytes)}
                                            </span>
                                        </p>
                                        {#if archivosDoc.length > 1}
                                            <button
                                                class="text-xs font-medium text-rose-600 underline-offset-2 hover:underline disabled:opacity-50"
                                                type="button"
                                                disabled={docGuardando}
                                                onclick={quitarTodosArchivos}
                                            >
                                                Quitar todos
                                            </button>
                                        {/if}
                                    </div>
                                    <ul
                                        class="divide-y divide-slate-100"
                                        aria-label="Archivos seleccionados"
                                    >
                                        {#each archivosDoc as item (item.id)}
                                            <li class="flex items-center gap-2.5 px-3 py-2">
                                                <span
                                                    class="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-md bg-slate-50 text-slate-500 ring-1 ring-slate-200"
                                                    aria-hidden="true"
                                                >
                                                    <Icono
                                                        nombre={esImagen(item.mime)
                                                            ? 'imagen'
                                                            : 'documento'}
                                                        clase="h-4 w-4"
                                                    />
                                                </span>
                                                <div class="min-w-0 flex-1">
                                                    <p
                                                        class="truncate text-xs font-medium text-slate-800"
                                                        title={item.nombre}
                                                    >
                                                        {item.nombre}
                                                    </p>
                                                    <p class="mt-0.5 text-[11px] text-slate-500">
                                                        {formatearTamano(item.tamano)} ·
                                                        {etiquetaMime(item.mime)}
                                                    </p>
                                                </div>
                                                <button
                                                    class="shrink-0 rounded-md px-2 py-1 text-[11px] font-medium text-rose-600 hover:bg-rose-50 disabled:opacity-50"
                                                    type="button"
                                                    disabled={docGuardando}
                                                    aria-label={`Quitar ${item.nombre}`}
                                                    onclick={() => quitarArchivo(item.id)}
                                                >
                                                    Quitar
                                                </button>
                                            </li>
                                        {/each}
                                    </ul>
                                </div>
                            {/if}
                        </div>

                        <div class="grid gap-3 sm:grid-cols-2">
                            <label class="block text-sm">
                                <span
                                    class="mb-1.5 flex items-center justify-between gap-2 text-xs font-medium text-slate-600"
                                >
                                    <span>
                                        Nombre del documento
                                        <span class="font-normal text-slate-500">
                                            (opcional)
                                        </span>
                                    </span>
                                    <span class="font-normal tabular-nums text-slate-500">
                                        {docForm.nombre_doc.length}/150
                                    </span>
                                </span>
                                <input
                                    class="campo"
                                    autocomplete="off"
                                    maxlength="150"
                                    disabled={docGuardando}
                                    placeholder={archivosDoc.length > 1
                                        ? 'Se aplica a todos los archivos de esta carga'
                                        : 'Opcional; por defecto DOCUMENTO'}
                                    bind:value={docForm.nombre_doc}
                                />
                                <span class="mt-1 block text-[11px] text-slate-500">
                                    Si se deja vacío, los documentos se guardan como “DOCUMENTO”.
                                </span>
                            </label>
                            <label class="block text-sm">
                                <span
                                    class="mb-1.5 flex items-center justify-between gap-2 text-xs font-medium text-slate-600"
                                >
                                    <span>
                                        Comentario
                                        <span class="font-normal text-slate-500">
                                            (opcional)
                                        </span>
                                    </span>
                                    <span class="font-normal tabular-nums text-slate-500">
                                        {docForm.comentario.length}/500
                                    </span>
                                </span>
                                <textarea
                                    class="campo min-h-[84px] resize-y"
                                    maxlength="500"
                                    disabled={docGuardando}
                                    placeholder="Notas o referencia del documento"
                                    bind:value={docForm.comentario}
                                ></textarea>
                                {#if archivosDoc.length > 1}
                                    <span class="mt-1 block text-[11px] text-slate-500">
                                        Se guardará en cada archivo de esta carga.
                                    </span>
                                {/if}
                            </label>
                        </div>

                        {#if errorFormDoc}
                            <div
                                class="flex items-start gap-2 rounded-lg border border-rose-200 bg-rose-50 px-3 py-2.5 text-sm text-rose-700"
                                role="alert"
                            >
                                <Icono nombre="alerta" clase="mt-0.5 h-4 w-4 shrink-0" />
                                <p class="min-w-0 break-words">{errorFormDoc}</p>
                            </div>
                        {/if}

                        {#if docGuardando}
                            <div class="space-y-1.5" role="status" aria-live="polite">
                                <div
                                    class="flex items-center justify-between gap-2 text-xs text-slate-600"
                                >
                                    <span>
                                        {docProgreso
                                            ? `Subiendo archivo ${docProgreso}…`
                                            : 'Preparando archivos…'}
                                    </span>
                                    <span class="tabular-nums text-slate-500">
                                        {docProgresoPct}%
                                    </span>
                                </div>
                                <div
                                    class="h-1.5 overflow-hidden rounded-full bg-slate-100"
                                    role="progressbar"
                                    aria-valuemin="0"
                                    aria-valuemax="100"
                                    aria-valuenow={docProgresoPct}
                                    aria-label="Progreso de subida"
                                >
                                    <div
                                        class="h-full rounded-full bg-institucional-500 transition-all"
                                        style:width={`${Math.max(4, docProgresoPct)}%`}
                                    ></div>
                                </div>
                            </div>
                        {/if}

                        <div
                            class="flex flex-col-reverse gap-2 sm:flex-row sm:items-center sm:justify-between"
                        >
                            <p class="text-[11px] text-slate-500" role="status" aria-live="polite">
                                {#if docGuardando}
                                    No cierres esta ventana mientras se suben los archivos.
                                {:else if archivosDoc.length === 0}
                                    Selecciona al menos un archivo para continuar.
                                {:else}
                                    {archivosDoc.length} archivo{archivosDoc.length === 1 ? '' : 's'}
                                    listo{archivosDoc.length === 1 ? '' : 's'} para subir.
                                {/if}
                            </p>
                            <button
                                class="btn-primario px-4 py-2 text-xs"
                                type="submit"
                                disabled={docGuardando || archivosDoc.length === 0}
                            >
                                <Icono nombre="subir" clase="h-3.5 w-3.5" />
                                {docGuardando
                                    ? docProgreso
                                        ? `Subiendo (${docProgreso})…`
                                        : 'Subiendo…'
                                    : archivosDoc.length === 0
                                      ? 'Subir archivos'
                                      : `Subir ${archivosDoc.length} archivo${archivosDoc.length === 1 ? '' : 's'}`}
                            </button>
                        </div>
                    </form>
                </section>
            {/if}
        </div>
    </Modal>
{/if}

<!-- Modal de vista previa de documento del FUD -->
{#if vistaPrevia}
    <Modal
        titulo={`Vista previa · ${vistaPrevia.nombre}`}
        ancho={95}
        oncerrar={cerrarVistaPrevia}
    >
        <div class="space-y-3">
            <div
                class="flex flex-wrap items-center gap-x-4 gap-y-1 rounded-lg border border-slate-200 bg-slate-50 px-3 py-2 text-xs text-slate-600"
            >
                <span class="min-w-0 break-all">
                    <span class="font-medium text-slate-700">Nombre:</span>
                    {vistaPrevia.nombre}
                </span>
                <span>
                    <span class="font-medium text-slate-700">Tipo:</span>
                    {etiquetaMime(vistaPrevia.mime)}
                </span>
                {#if vistaPrevia.tamano !== null}
                    <span>
                        <span class="font-medium text-slate-700">Tamaño:</span>
                        {formatearTamano(vistaPrevia.tamano)}
                    </span>
                {/if}
            </div>
            {#if vistaPrevia.mime === 'application/pdf'}
                <iframe
                    src={vistaPrevia.url}
                    title={`Vista previa de ${vistaPrevia.nombre}`}
                    class="h-[min(70vh,calc(100dvh-15rem))] min-h-[180px] w-full rounded-lg border border-slate-200 bg-white"
                ></iframe>
            {:else}
                <img
                    src={vistaPrevia.url}
                    alt={`Vista previa de ${vistaPrevia.nombre}`}
                    class="mx-auto block max-h-[min(70vh,calc(100dvh-15rem))] max-w-full rounded-lg border border-slate-200 object-contain"
                />
            {/if}
            <div class="flex justify-end">
                <button
                    class="btn-secundario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={cerrarVistaPrevia}
                >
                    Cerrar
                </button>
            </div>
        </div>
    </Modal>
{/if}

<!-- Modal de registro -->
{#if modalReg}
    <Modal
        titulo={editandoRegId !== null ? 'Editar registro' : 'Nuevo registro'}
        ancho={90}
        oncerrar={cerrarModalReg}
    >
        {#if cargandoDetalleReg}
            <div class="space-y-4" aria-busy="true" aria-label="Cargando registro">
                {#each Array(2) as _seccion}
                    <div class="rounded-xl border border-slate-200 p-5">
                        <div class="h-4 w-40 animate-pulse rounded bg-slate-200"></div>
                        <div class="mt-4 grid gap-3 sm:grid-cols-3">
                            {#each Array(6) as _campo}
                                <div class="h-9 animate-pulse rounded-lg bg-slate-100"></div>
                            {/each}
                        </div>
                    </div>
                {/each}
            </div>
            <p class="sr-only" role="status">Cargando datos del registro…</p>
        {:else if errorCargaReg}
            <div
                class="flex flex-col items-center gap-3 rounded-xl border border-rose-200 bg-rose-50/60 px-4 py-8 text-center"
                role="alert"
            >
                <Icono nombre="alerta" clase="h-8 w-8 text-rose-500" />
                <div>
                    <p class="text-sm font-medium text-rose-800">No se pudo cargar el registro</p>
                    <p class="mx-auto mt-1 max-w-lg break-words text-xs text-rose-700">
                        {errorCargaReg}
                    </p>
                </div>
                <div class="flex gap-2">
                    <button
                        class="btn-secundario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={cerrarModalReg}
                    >
                        Cerrar
                    </button>
                    <button
                        class="btn-primario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={reintentarDetalleRegistro}
                    >
                        Reintentar
                    </button>
                </div>
            </div>
        {:else}
            <form
                class="space-y-4"
                onsubmit={(evento) => {
                    evento.preventDefault();
                    guardarRegistro();
                }}
            >
                <nav
                    class="sticky top-0 z-10 -mx-4 flex gap-1 overflow-x-auto border-b border-slate-200 bg-white/95 px-4 py-2 backdrop-blur sm:-mx-5 sm:px-5"
                    aria-label="Secciones del formulario de registro"
                >
                    {#each seccionesRegVisibles as seccion (seccion.id)}
                        <button
                            class="shrink-0 rounded-full px-2.5 py-1 text-xs font-medium transition {seccionReg ===
                            seccion.id
                                ? 'bg-institucional-50 text-institucional-700'
                                : 'text-slate-600 hover:bg-institucional-50 hover:text-institucional-700'}"
                            type="button"
                            aria-current={seccionReg === seccion.id ? 'page' : undefined}
                            onclick={() => seleccionarSeccionReg(seccion.id)}
                        >
                            {seccion.corto}
                        </button>
                    {/each}
                </nav>

                {#if seccionRegDatosActual}
                    <section class="rounded-xl border border-slate-200 bg-white p-4 sm:p-5">
                        <header class="mb-3">
                            <h3 class="text-sm font-semibold text-slate-800">
                                {seccionRegDatosActual.titulo}
                            </h3>
                            <p class="mt-0.5 text-xs text-slate-500">
                                {seccionRegDatosActual.descripcion}
                            </p>
                        </header>
                        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                            {#each seccionRegDatosActual.campos as campo (campo.clave)}
                                {@const bloqueadoAdmin =
                                    campo.soloAdmin === true && !app.esAdministrador()}
                                <label class="block text-sm {campo.ancho ?? ''}">
                                    <span
                                        class="mb-1 flex items-center gap-1 text-xs font-medium text-slate-600"
                                    >
                                        {campo.etiqueta}
                                        {#if campo.requerido}
                                            <span class="text-rose-600" aria-hidden="true">*</span>
                                        {/if}
                                        {#if campo.soloAdmin}
                                            <span
                                                class="ml-auto text-[11px] font-normal text-slate-400"
                                            >
                                                Solo administrador
                                            </span>
                                        {/if}
                                    </span>
                                    {#if campo.tipo === 'select'}
                                        <select
                                            class="campo {bloqueadoAdmin
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            disabled={bloqueadoAdmin}
                                            aria-required={campo.requerido ? 'true' : undefined}
                                            bind:value={formReg[campo.clave]}
                                        >
                                            <option value="">Sin especificar</option>
                                            {#each campo.opciones ?? [] as opcion (opcion.valor)}
                                                <option value={opcion.valor}>{opcion.etiqueta}</option>
                                            {/each}
                                            {#if formReg[campo.clave] &&
                                            !(campo.opciones ?? []).some(
                                                (opcion) => opcion.valor === formReg[campo.clave]
                                            )}
                                                <option value={formReg[campo.clave]}>
                                                    {formReg[campo.clave]}
                                                </option>
                                            {/if}
                                        </select>
                                    {:else if campo.tipo === 'area'}
                                        <textarea
                                            class="campo min-h-24 resize-y {bloqueadoAdmin
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            placeholder={campo.placeholder ?? ''}
                                            disabled={bloqueadoAdmin}
                                            aria-required={campo.requerido ? 'true' : undefined}
                                            bind:value={formReg[campo.clave]}
                                        ></textarea>
                                    {:else if campo.tipo === 'fecha'}
                                        <input
                                            class="campo {bloqueadoAdmin
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            type="date"
                                            disabled={bloqueadoAdmin}
                                            bind:value={formReg[campo.clave]}
                                        />
                                    {:else if campo.tipo === 'numero'}
                                        <input
                                            class="campo {bloqueadoAdmin
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            type="text"
                                            inputmode="numeric"
                                            autocomplete="off"
                                            placeholder={campo.placeholder ?? ''}
                                            disabled={bloqueadoAdmin}
                                            aria-required={campo.requerido ? 'true' : undefined}
                                            bind:value={formReg[campo.clave]}
                                        />
                                    {:else if campo.tipo === 'email'}
                                        <input
                                            class="campo {bloqueadoAdmin
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            type="email"
                                            autocomplete="off"
                                            placeholder={campo.placeholder ?? ''}
                                            disabled={bloqueadoAdmin}
                                            aria-required={campo.requerido ? 'true' : undefined}
                                            bind:value={formReg[campo.clave]}
                                        />
                                    {:else}
                                        <input
                                            class="campo {bloqueadoAdmin
                                                ? 'bg-slate-100 text-slate-600'
                                                : ''}"
                                            type="text"
                                            autocomplete="off"
                                            placeholder={campo.placeholder ?? ''}
                                            disabled={bloqueadoAdmin}
                                            aria-required={campo.requerido ? 'true' : undefined}
                                            bind:value={formReg[campo.clave]}
                                        />
                                    {/if}
                                </label>
                            {/each}
                        </div>
                    </section>
                {:else if seccionReg === 'seguimiento'}
                    <section class="space-y-3 rounded-xl border border-slate-200 bg-white p-4 sm:p-5">
                        <header>
                            <h3 class="text-sm font-semibold text-slate-800">Seguimiento</h3>
                            <p class="mt-0.5 text-xs text-slate-500">
                                Historial de seguimientos registrados para este registro.
                            </p>
                        </header>
                        {#if seguimientosReg.length === 0}
                            <p
                                class="rounded-lg border border-dashed border-slate-300 px-4 py-6 text-center text-xs text-slate-500"
                            >
                                Sin seguimientos registrados.
                            </p>
                        {:else}
                            <div class="max-h-[50vh] overflow-auto rounded-lg border border-slate-200">
                                <table class="tabla min-w-[720px]">
                                    <thead>
                                        <tr>
                                            <th>Fecha</th>
                                            <th>Tipo</th>
                                            <th>Comentario</th>
                                            <th>Adscripción</th>
                                            <th>Usuario</th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {#each seguimientosReg as seguimiento, indice (`${seguimiento.id}-${indice}`)}
                                            <tr>
                                                <td
                                                    class="whitespace-nowrap text-xs text-slate-600"
                                                >
                                                    {formatearFechaCorta(seguimiento.fecha)}
                                                </td>
                                                <td
                                                    class="whitespace-nowrap text-xs text-slate-700"
                                                >
                                                    {seguimiento.tipo || '—'}
                                                </td>
                                                <td
                                                    class="max-w-80 whitespace-normal break-words text-xs text-slate-700"
                                                >
                                                    {seguimiento.comentario || '—'}
                                                </td>
                                                <td
                                                    class="whitespace-nowrap text-xs text-slate-600"
                                                >
                                                    {seguimiento.adscrip ?? '—'}
                                                </td>
                                                <td
                                                    class="whitespace-nowrap text-xs text-slate-600"
                                                >
                                                    {seguimiento.usuario_nombre || '—'}
                                                </td>
                                            </tr>
                                        {/each}
                                    </tbody>
                                </table>
                            </div>
                        {/if}
                    </section>
                {:else if seccionReg === 'formatos'}
                    <section class="space-y-3 rounded-xl border border-slate-200 bg-white p-4 sm:p-5">
                        <header>
                            <h3 class="text-sm font-semibold text-slate-800">Formatos</h3>
                            <p class="mt-0.5 text-xs text-slate-500">
                                Formatos oficiales vinculados al registro.
                            </p>
                        </header>
                        {#if editandoRegId === null}
                            <p
                                class="rounded-lg border border-slate-200 bg-slate-50 px-3 py-2 text-xs text-slate-600"
                            >
                                Guarda el registro antes de generar documentos.
                            </p>
                        {:else}
                            {#if registroYaGenerado}
                                <p
                                    class="rounded-lg border border-slate-200 bg-slate-50 px-3 py-2 text-xs text-slate-600"
                                >
                                    El expediente ya tiene un Registro, Memo y Oficio generados. No se
                                    puede generar nuevamente.
                                </p>
                            {:else}
                                <p
                                    class="rounded-lg border border-slate-200 bg-slate-50 px-3 py-2 text-xs text-slate-600"
                                >
                                    Genera el Memo y Oficio oficiales para este registro. Esta operación
                                    requiere conexión con la base FUD.
                                </p>
                            {/if}
                            {#if app.permiso('registros:editar')}
                                <div class="flex flex-wrap items-center gap-2">
                                    <button
                                        class="btn-primario px-3 py-1.5 text-xs"
                                        type="button"
                                        onclick={generarRegistro}
                                        disabled={registroYaGenerado || generandoReg || guardandoReg}
                                    >
                                        {generandoReg ? 'Generando…' : 'Generar Registro'}
                                    </button>
                                </div>
                            {/if}
                            <div class="space-y-2 border-t border-slate-100 pt-3">
                                <p
                                    class="text-xs font-semibold uppercase tracking-wide text-slate-500"
                                >
                                    Formatos oficiales
                                </p>
                                <div
                                    class="grid gap-2 sm:grid-cols-3"
                                    role="group"
                                    aria-label="Formatos oficiales del registro"
                                >
                                    {#each FORMATOS_REGISTRO as formato (formato.clave)}
                                        {@const deshabilitado =
                                            formatoRegistroDeshabilitado(formato.clave)}
                                        <button
                                            type="button"
                                            class="inline-flex items-center gap-2 text-left text-sm font-medium text-institucional-600 underline-offset-2 hover:text-institucional-700 hover:underline disabled:cursor-not-allowed disabled:text-slate-400 disabled:no-underline"
                                            disabled={deshabilitado ||
                                                generandoFormatoReg !== null ||
                                                guardandoReg}
                                            title={deshabilitado
                                                ? motivoFormatoDeshabilitado(formato.clave)
                                                : `Generar ${formato.etiqueta}`}
                                            onclick={() =>
                                                generarFormatoRegistro(formato.clave)}
                                        >
                                            <Icono nombre="editar" clase="h-4 w-4 shrink-0" />
                                            <span>
                                                {generandoFormatoReg === formato.clave
                                                    ? 'Generando…'
                                                    : formato.etiqueta}
                                            </span>
                                        </button>
                                    {/each}
                                </div>
                            </div>
                            {#if registroYaGenerado}
                                <dl
                                    class="grid gap-2 rounded-lg border border-slate-200 bg-slate-50/60 p-3 text-xs sm:grid-cols-2"
                                >
                                    <div>
                                        <dt class="font-medium text-slate-500">Memo</dt>
                                        <dd class="mt-0.5 font-mono text-slate-700">
                                            {formReg.memodireccion || '—'}
                                        </dd>
                                    </div>
                                    <div>
                                        <dt class="font-medium text-slate-500">Oficio</dt>
                                        <dd class="mt-0.5 font-mono text-slate-700">
                                            {formReg.oficio_reg || '—'}
                                        </dd>
                                    </div>
                                    <div>
                                        <dt class="font-medium text-slate-500">Fecha de registro</dt>
                                        <dd class="mt-0.5 text-slate-700">
                                            {formReg.FECHAREGISTRO || '—'}
                                        </dd>
                                    </div>
                                    <div>
                                        <dt class="font-medium text-slate-500">Grupo</dt>
                                        <dd class="mt-0.5 text-slate-700">
                                            {formReg.grupos_e || '—'}
                                        </dd>
                                    </div>
                                </dl>
                            {/if}
                        {/if}
                        {#if idFudRegistro() === null}
                            <p class="text-xs text-slate-500">
                                El registro no tiene un ID de FUD vinculado.
                            </p>
                        {:else if app.permiso('fud:leer')}
                            <button
                                class="btn-secundario px-3 py-1.5 text-xs"
                                type="button"
                                onclick={abrirFudDesdeRegistro}
                            >
                                Abrir FUD
                            </button>
                        {/if}
                    </section>
                {:else if seccionReg === 'documentos'}
                    <section class="space-y-4 rounded-xl border border-slate-200 bg-white p-4 sm:p-5">
                        <header class="flex flex-wrap items-start justify-between gap-2">
                            <div>
                                <h3 class="text-sm font-semibold text-slate-800">Documentos</h3>
                                <p class="mt-0.5 text-xs text-slate-500">
                                    Documentos del FUD relacionado.
                                </p>
                            </div>
                            {#if idFudRegistro() !== null && app.permiso('fud_documentos:leer')}
                                <div class="flex items-center gap-2">
                                    {#if !documentosRegistroCargando && documentosRegistro.length > 0}
                                        <span class="text-xs text-slate-500">
                                            {documentosRegistro.length}
                                            documento{documentosRegistro.length === 1 ? '' : 's'}
                                        </span>
                                    {/if}
                                    <BotonIcono
                                        nombre="actualizar"
                                        etiqueta="Actualizar documentos"
                                        chico
                                        disabled={documentosRegistroCargando}
                                        onclick={() => cargarDocumentosRegistro()}
                                    />
                                </div>
                            {/if}
                        </header>
                        {#if idFudRegistro() === null}
                            <p
                                class="rounded-lg border border-slate-200 bg-slate-50 px-3 py-2 text-xs text-slate-600"
                            >
                                El registro no tiene un ID de FUD vinculado.
                            </p>
                        {:else if !app.permiso('fud_documentos:leer')}
                            <p class="text-xs text-slate-500">
                                No tiene permiso para consultar los documentos del FUD vinculado.
                            </p>
                        {:else if documentosRegistroCargando}
                            <div class="space-y-2" aria-hidden="true">
                                {#each Array(3) as _doc}
                                    <div class="h-16 animate-pulse rounded-xl bg-slate-100"></div>
                                {/each}
                            </div>
                            <p class="sr-only" role="status">Cargando documentos…</p>
                        {:else if documentosRegistroError}
                            <div
                                class="flex items-start gap-2 rounded-lg border border-rose-200 bg-rose-50 px-3 py-2.5 text-sm text-rose-700"
                                role="alert"
                            >
                                <Icono nombre="alerta" clase="mt-0.5 h-4 w-4 shrink-0" />
                                <div class="min-w-0">
                                    <p class="break-words">
                                        No se pudieron cargar los documentos: {documentosRegistroError}
                                    </p>
                                    <button
                                        class="mt-1 text-xs font-medium underline underline-offset-2"
                                        type="button"
                                        onclick={() => cargarDocumentosRegistro()}
                                    >
                                        Reintentar
                                    </button>
                                </div>
                            </div>
                        {:else if documentosRegistro.length === 0}
                            <div
                                class="rounded-xl border border-dashed border-slate-300 bg-slate-50/40 px-4 py-8 text-center"
                            >
                                <span
                                    class="mx-auto flex h-10 w-10 items-center justify-center rounded-full bg-white text-slate-400 ring-1 ring-slate-200"
                                    aria-hidden="true"
                                >
                                    <Icono nombre="documento" clase="h-5 w-5" />
                                </span>
                                <p class="mt-2 text-sm font-medium text-slate-700">
                                    Este FUD no tiene documentos registrados
                                </p>
                                <p class="mt-1 text-xs text-slate-500">
                                    Los documentos asociados al FUD aparecerán aquí.
                                </p>
                            </div>
                        {:else}
                            <ul
                                class="divide-y divide-slate-100 overflow-hidden rounded-xl border border-slate-200"
                                aria-label="Documentos del FUD vinculado"
                            >
                                {#each documentosRegistro as documento (documento.id)}
                                    {@const titulo = tituloDocumento(documento)}
                                    {@const archivoNombre = nombreArchivoDocumento(documento)}
                                    <li class="flex items-start gap-3 px-3 py-3 sm:px-4">
                                        <span
                                            class="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border {documento.tiene_archivo
                                                ? 'border-institucional-100 bg-institucional-50 text-institucional-700'
                                                : 'border-slate-200 bg-slate-50 text-slate-400'}"
                                            aria-hidden="true"
                                        >
                                            <Icono
                                                nombre={esImagen(documento.archivo_mime)
                                                    ? 'imagen'
                                                    : 'documento'}
                                                clase="h-4 w-4"
                                            />
                                        </span>
                                        <div class="min-w-0 flex-1">
                                            <p
                                                class="break-words text-sm font-medium text-slate-800"
                                                title={titulo}
                                            >
                                                {titulo}
                                            </p>
                                            {#if archivoNombre && archivoNombre !== titulo}
                                                <p
                                                    class="mt-0.5 break-all text-xs text-slate-500"
                                                    title={archivoNombre}
                                                >
                                                    {archivoNombre}
                                                </p>
                                            {/if}
                                            {#if documento.comentario}
                                                <p
                                                    class="mt-1 break-words text-xs leading-5 text-slate-600"
                                                >
                                                    {documento.comentario}
                                                </p>
                                            {/if}
                                            <p
                                                class="mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[11px] text-slate-500"
                                            >
                                                <time datetime={documento.created_at || undefined}>
                                                    {formatearFechaHora(documento.created_at)}
                                                </time>
                                                {#if documento.archivo_tamano !== null &&
                                                documento.archivo_tamano !== undefined}
                                                    <span aria-hidden="true">·</span>
                                                    <span>
                                                        {formatearTamano(documento.archivo_tamano)}
                                                    </span>
                                                {/if}
                                                {#if documento.archivo_mime}
                                                    <span aria-hidden="true">·</span>
                                                    <span class="font-medium text-slate-600">
                                                        {etiquetaMime(documento.archivo_mime)}
                                                    </span>
                                                {/if}
                                            </p>
                                        </div>
                                        <span
                                            class="mt-0.5 shrink-0 text-[11px] font-medium {documento.tiene_archivo
                                                ? 'text-emerald-700'
                                                : 'text-amber-700'}"
                                        >
                                            {documento.tiene_archivo ? 'Disponible' : 'Sin archivo'}
                                        </span>
                                    </li>
                                {/each}
                            </ul>
                        {/if}
                    </section>
                {/if}

                {#if errorFormularioReg}
                    <p
                        class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700"
                        role="alert"
                    >
                        {errorFormularioReg}
                    </p>
                {/if}

                <div
                    class="sticky bottom-0 z-10 -mx-4 flex flex-col-reverse gap-2 border-t border-slate-200 bg-white/95 px-4 py-3 backdrop-blur sm:-mx-5 sm:flex-row sm:items-center sm:justify-between sm:px-5"
                >
                    <p class="text-xs text-slate-500">
                        {editandoRegId !== null
                            ? 'Los cambios se guardan al confirmar.'
                            : 'Revise la información antes de crear el registro.'}
                    </p>
                    <div class="flex flex-col-reverse gap-2 sm:flex-row sm:items-center">
                        <button
                            class="btn-secundario"
                            type="button"
                            onclick={cerrarModalReg}
                            disabled={guardandoReg}
                        >
                            Cancelar
                        </button>
                        <button class="btn-primario" type="submit" disabled={guardandoReg}>
                            {guardandoReg
                                ? 'Guardando…'
                                : editandoRegId !== null
                                  ? 'Guardar cambios'
                                  : 'Crear registro'}
                        </button>
                    </div>
                </div>
            </form>
        {/if}
    </Modal>
{/if}

<!-- Modal de asesor -->
{#if modalAsesor}
    <Modal
        titulo={editandoAsesorId !== null ? 'Editar asesor' : 'Nuevo asesor'}
        oncerrar={cerrarModalAsesor}
    >
        <form
            class="space-y-4"
            onsubmit={(evento) => {
                evento.preventDefault();
                guardarAsesor();
            }}
        >
            <div class="grid gap-3 sm:grid-cols-2">
                <label class="block text-sm sm:col-span-2">
                    <span class="mb-1 block font-medium text-slate-600">Nombre completo</span>
                    <input
                        class="campo"
                        autocomplete="off"
                        maxlength="200"
                        required
                        bind:value={formAsesor.nombre}
                    />
                </label>
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Correo electrónico</span>
                    <input
                        class="campo"
                        type="email"
                        autocomplete="off"
                        placeholder="correo@institucion.gob.mx"
                        bind:value={formAsesor.correo}
                    />
                </label>
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Teléfono</span>
                    <input
                        class="campo font-mono"
                        type="tel"
                        autocomplete="off"
                        placeholder="222 000 0000"
                        bind:value={formAsesor.telefono}
                    />
                </label>
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Sexo</span>
                    <select class="campo" bind:value={formAsesor.sexo}>
                        <option value="">Sin definir</option>
                        <option value="true">Hombre</option>
                        <option value="false">Mujer</option>
                    </select>
                </label>
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Estatus</span>
                    <select class="campo" bind:value={formAsesor.status}>
                        <option value="1">Activo</option>
                        <option value="0">Inactivo</option>
                    </select>
                </label>
                <label class="block text-sm sm:col-span-2">
                    <span class="mb-1 block font-medium text-slate-600">Comentario</span>
                    <textarea
                        class="campo h-24 resize-y"
                        maxlength="2000"
                        bind:value={formAsesor.comentario}
                    ></textarea>
                </label>
            </div>

            {#if errorFormAsesor}
                <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">
                    {errorFormAsesor}
                </p>
            {/if}

            <div class="flex flex-col-reverse gap-2 border-t border-slate-100 pt-4 sm:flex-row sm:justify-end">
                <button
                    class="btn-secundario"
                    type="button"
                    onclick={cerrarModalAsesor}
                    disabled={guardandoAsesor}
                >
                    Cancelar
                </button>
                <button class="btn-primario" type="submit" disabled={guardandoAsesor}>
                    {guardandoAsesor
                        ? 'Guardando…'
                        : editandoAsesorId !== null
                          ? 'Guardar cambios'
                          : 'Crear asesor'}
                </button>
            </div>
        </form>
    </Modal>
{/if}

<!-- Modal de designación -->
{#if modalDes}
    <Modal
        titulo={editandoDesId !== null ? 'Editar designación' : 'Nueva designación'}
        ancho={72}
        oncerrar={cerrarModalDes}
    >
        {#if cargandoDetalleDes}
            <div class="space-y-4" aria-busy="true" aria-label="Cargando designación">
                {#each Array(2) as _bloque}
                    <div class="rounded-xl border border-slate-200 p-5">
                        <div class="h-4 w-40 animate-pulse rounded bg-slate-200"></div>
                        <div class="mt-4 grid gap-3 sm:grid-cols-2">
                            {#each Array(4) as _campo}
                                <div class="h-9 animate-pulse rounded-lg bg-slate-100"></div>
                            {/each}
                        </div>
                    </div>
                {/each}
            </div>
            <p class="sr-only" role="status">Cargando datos de la designación…</p>
        {:else if errorCargaDes}
            <div
                class="flex flex-col items-center gap-3 rounded-xl border border-rose-200 bg-rose-50/60 px-4 py-8 text-center"
                role="alert"
            >
                <Icono nombre="alerta" clase="h-8 w-8 text-rose-500" />
                <div>
                    <p class="text-sm font-medium text-rose-800">No se pudo cargar la designación</p>
                    <p class="mx-auto mt-1 max-w-lg break-words text-xs text-rose-700">
                        {errorCargaDes}
                    </p>
                </div>
                <div class="flex gap-2">
                    <button
                        class="btn-secundario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={cerrarModalDes}
                    >
                        Cerrar
                    </button>
                    <button
                        class="btn-primario px-3 py-1.5 text-xs"
                        type="button"
                        onclick={reintentarDetalleDesignacion}
                    >
                        Reintentar
                    </button>
                </div>
            </div>
        {:else}
            <form
                class="space-y-5"
                onsubmit={(evento) => {
                    evento.preventDefault();
                    guardarDesignacion();
                }}
            >
                <section class="rounded-2xl border border-slate-200/90 bg-white p-4 shadow-sm sm:p-5">
                    <header class="mb-4 flex items-start gap-3">
                        <span
                            class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-institucional-50 text-xs font-bold text-institucional-700"
                        >
                            1
                        </span>
                        <div class="min-w-0">
                            <h3 class="text-sm font-semibold text-slate-900">
                                Expediente y asesor
                            </h3>
                            <p class="mt-0.5 text-xs leading-relaxed text-slate-500">
                                {editandoDesId === null
                                    ? formDes.asunto === 'RA' &&
                                      formDes.crear_expediente === 'existente'
                                        ? 'Se vinculará la RA a un expediente existente y se asignará el asesor.'
                                        : 'Se creará un expediente nuevo en FUDs y se asignará el asesor.'
                                    : 'Identifique el FUD y el asesor asignado.'}
                            </p>
                        </div>
                    </header>
                    <div class="grid gap-4 sm:grid-cols-2">
                        {#if editandoDesId !== null}
                            <label class="block text-sm">
                                <span
                                    class="mb-1.5 flex items-center justify-between gap-2 text-xs font-medium text-slate-600"
                                >
                                    <span>ID del FUD</span>
                                    <span class="text-[11px] font-normal text-slate-400">
                                        Solo lectura
                                    </span>
                                </span>
                                <input
                                    class="campo bg-slate-100 font-mono text-slate-600"
                                    type="text"
                                    inputmode="numeric"
                                    autocomplete="off"
                                    required
                                    readonly
                                    bind:value={formDes.fud_id}
                                />
                            </label>
                        {/if}
                        <label class="block text-sm">
                            <span
                                class="mb-1.5 flex items-center justify-between gap-2 text-xs font-medium text-slate-600"
                            >
                                <span>
                                    Asesor asignado
                                    <span class="text-rose-500" aria-hidden="true">*</span>
                                </span>
                                {#if asesoresActivosCargando}
                                    <span class="text-[11px] font-normal text-slate-400">
                                        Cargando…
                                    </span>
                                {/if}
                            </span>
                            <select
                                class="campo"
                                required
                                disabled={asesoresActivosCargando}
                                bind:value={formDes.asesor_id}
                            >
                                <option value="">
                                    {asesoresActivosCargando
                                        ? 'Cargando asesores…'
                                        : 'Seleccione un asesor'}
                                </option>
                                {#each opcionesAsesor as opcion (opcion.valor)}
                                    <option value={opcion.valor}>{opcion.etiqueta}</option>
                                {/each}
                            </select>
                            {#if asesoresActivosError}
                                <span
                                    class="mt-1.5 flex flex-wrap items-center gap-2 text-[11px] text-rose-600"
                                >
                                    {asesoresActivosError}
                                    <button
                                        class="font-medium underline"
                                        type="button"
                                        onclick={() => cargarAsesoresActivos()}
                                    >
                                        Reintentar
                                    </button>
                                </span>
                            {:else if !asesoresActivosCargando && opcionesAsesor.length === 0}
                                <span class="mt-1.5 block text-[11px] text-amber-700">
                                    No hay asesores activos registrados. Cree o active un asesor
                                    primero.
                                </span>
                            {/if}
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Asunto
                            </span>
                            <select class="campo" bind:value={formDes.asunto}>
                                <option value="">Sin especificar</option>
                                <option value="AA">AA</option>
                                <option value="RA">RA</option>
                                {#if formDes.asunto && formDes.asunto !== 'AA' && formDes.asunto !== 'RA'}
                                    <option value={formDes.asunto}>{formDes.asunto}</option>
                                {/if}
                            </select>
                        </label>
                        {#if editandoDesId === null && formDes.asunto === 'RA'}
                            <label class="block text-sm sm:col-span-2">
                                <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                    ¿Se creará un nuevo expediente?
                                    <span class="text-rose-500" aria-hidden="true">*</span>
                                </span>
                                <select class="campo" required bind:value={formDes.crear_expediente}>
                                    <option value="">Seleccione una opción</option>
                                    <option value="nuevo">Sí, crear nuevo expediente</option>
                                    <option value="existente">No, usar expediente existente</option>
                                </select>
                            </label>
                            {#if formDes.crear_expediente === 'existente'}
                                <label class="block text-sm sm:col-span-2">
                                    <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                        Número de expediente
                                        <span class="text-rose-500" aria-hidden="true">*</span>
                                    </span>
                                    <input
                                        class="campo font-mono"
                                        type="text"
                                        autocomplete="off"
                                        required
                                        placeholder="Ej. 00006174/2026"
                                        bind:value={formDes.numero_expediente}
                                    />
                                    <span class="mt-1.5 block text-[11px] leading-relaxed text-slate-500">
                                        Escriba el número único del FUD al que se realizará la RA;
                                        también puede usar el número de expediente numérico.
                                    </span>
                                </label>
                            {/if}
                        {/if}
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Fecha
                            </span>
                            <input class="campo" type="date" bind:value={formDes.fecha} />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Fecha de recepción SAJ
                            </span>
                            <input
                                class="campo"
                                type="date"
                                bind:value={formDes.fecha_recepcion_saj}
                            />
                        </label>
                        <label class="block text-sm sm:col-span-2">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Registro de oficialía
                            </span>
                            <input
                                class="campo"
                                type="text"
                                autocomplete="off"
                                placeholder="Ej. 14076"
                                bind:value={formDes.reg_oficialia}
                            />
                            <span class="mt-1.5 block text-[11px] leading-relaxed text-slate-500">
                                Se usa para enlazar el documento en Paperless-ngx.
                            </span>
                        </label>
                    </div>
                </section>

                <section class="rounded-2xl border border-slate-200/90 bg-white p-4 shadow-sm sm:p-5">
                    <header class="mb-4 flex items-start gap-3">
                        <span
                            class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-institucional-50 text-xs font-bold text-institucional-700"
                        >
                            2
                        </span>
                        <div class="min-w-0">
                            <h3 class="text-sm font-semibold text-slate-900">
                                Oficios, recepción y destinatario
                            </h3>
                            <p class="mt-0.5 text-xs leading-relaxed text-slate-500">
                                Referencias de los oficios y datos que se imprimen en el formato.
                            </p>
                        </div>
                    </header>
                    <div class="grid gap-4 sm:grid-cols-2">
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Fecha del Oficio
                            </span>
                            <input
                                class="campo"
                                type="text"
                                autocomplete="off"
                                placeholder="Ej. 30 de noviembre de 2026"
                                bind:value={formDes.fecha_oficio}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                No. de oficio de autoridad
                            </span>
                            <input
                                class="campo font-mono"
                                type="text"
                                autocomplete="off"
                                placeholder="Ej. 89815/2026/JC"
                                bind:value={formDes.num_oficio_autoridad}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                No. de oficio SAJ
                            </span>
                            <input
                                class="campo font-mono"
                                type="text"
                                autocomplete="off"
                                placeholder="Ej. 10109"
                                bind:value={formDes.num_oficio_saj}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Instancia que dirige
                            </span>
                            <input
                                class="campo"
                                type="text"
                                autocomplete="off"
                                placeholder="Persona o autoridad a quien se dirige"
                                bind:value={formDes.inst_dirige}
                            />
                        </label>
                        <label class="block text-sm sm:col-span-2">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                CDI / NUAT / CJA / TOCA
                                <span class="text-rose-500" aria-hidden="true">*</span>
                            </span>
                            <input
                                class="campo font-mono"
                                type="text"
                                autocomplete="off"
                                required={editandoDesId === null && !(formDes.asunto === 'RA' && formDes.crear_expediente === 'existente')}
                                placeholder="Capture la carpeta, causa o toca"
                                bind:value={formDes.cdi_nuat_cja_toca}
                            />
                        </label>
                        <div
                            class="flex items-start gap-2 rounded-xl border border-sky-200 bg-sky-50/70 px-3 py-2 text-xs leading-relaxed text-sky-900 sm:col-span-2"
                        >
                            <span class="mt-0.5 shrink-0 font-semibold" aria-hidden="true">i</span>
                            <p>
                                La <strong>Instancia que dirige</strong> se imprime como destinatario del
                                oficio en el formato Word; la <strong>Fecha del Oficio</strong> se usa en
                                el texto del formato.
                            </p>
                        </div>
                    </div>
                </section>

                <section class="rounded-2xl border border-slate-200/90 bg-white p-4 shadow-sm sm:p-5">
                    <header class="mb-4 flex items-start gap-3">
                        <span
                            class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-institucional-50 text-xs font-bold text-institucional-700"
                        >
                            3
                        </span>
                        <div class="min-w-0">
                            <h3 class="text-sm font-semibold text-slate-900">
                                Partes y seguimiento
                            </h3>
                            <p class="mt-0.5 text-xs leading-relaxed text-slate-500">
                                Datos de la víctima, autoridad y firma.
                            </p>
                        </div>
                    </header>
                    <div class="grid gap-4 sm:grid-cols-2">
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Municipio
                            </span>
                            <input
                                class="campo"
                                type="text"
                                autocomplete="off"
                                bind:value={formDes.municipio}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Víctima
                                <span class="text-rose-500" aria-hidden="true">*</span>
                            </span>
                            <input
                                class="campo"
                                type="text"
                                autocomplete="off"
                                required={editandoDesId === null && !(formDes.asunto === 'RA' && formDes.crear_expediente === 'existente')}
                                bind:value={formDes.victima}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Autoridad que responde
                            </span>
                            <input
                                class="campo"
                                type="text"
                                autocomplete="off"
                                bind:value={formDes.autoridad_respuesta}
                            />
                        </label>
                        <label class="block text-sm">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Firmado por
                            </span>
                            <input
                                class="campo"
                                type="text"
                                autocomplete="off"
                                bind:value={formDes.firmado_por}
                            />
                        </label>
                        <label class="block text-sm sm:col-span-2">
                            <span class="mb-1.5 block text-xs font-medium text-slate-600">
                                Observación
                            </span>
                            <textarea
                                class="campo h-24 resize-y"
                                bind:value={formDes.observacion}
                            ></textarea>
                        </label>
                    </div>
                </section>

                {#if errorFormDes}
                    <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">
                        {errorFormDes}
                    </p>
                {/if}

                <div
                    class="sticky bottom-0 z-10 -mx-1 flex flex-col-reverse gap-2 border-t border-slate-200 bg-white/95 px-1 pb-1 pt-4 backdrop-blur sm:flex-row sm:justify-end"
                >
                    {#if editandoDesId !== null && app.permiso('designaciones:leer')}
                        <button
                            class="btn-secundario"
                            type="button"
                            onclick={() => editandoDesId !== null && generarWordDesignacion(editandoDesId)}
                            disabled={guardandoDes || generandoWordDesId !== null}
                        >
                            {generandoWordDesId === editandoDesId ? 'Generando…' : 'Generar Word'}
                        </button>
                    {/if}
                    <button
                        class="btn-secundario"
                        type="button"
                        onclick={cerrarModalDes}
                        disabled={guardandoDes}
                    >
                        Cancelar
                    </button>
                    <button class="btn-primario" type="submit" disabled={guardandoDes}>
                        {guardandoDes
                            ? 'Guardando…'
                            : editandoDesId !== null
                              ? 'Guardar cambios'
                              : 'Crear designación'}
                    </button>
                </div>
            </form>
        {/if}
    </Modal>
{/if}
