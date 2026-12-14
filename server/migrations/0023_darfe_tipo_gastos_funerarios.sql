-- Nuevo tipo de apoyo del DARFE: gastos funerarios.
ALTER TABLE darfes DROP CONSTRAINT IF EXISTS darfes_tipo_check;
ALTER TABLE darfes ADD CONSTRAINT darfes_tipo_check CHECK (tipo IN (
    'CANASTA',
    'REEMBOLSO',
    'APOYO PARA VIÁTICOS',
    'MEDICAMENTO',
    'OTRAS AYUDAS',
    'VIATICOS',
    'AYUDAS EN MATERIA DE SALUD',
    'GASTOS DE TRASLADO, HOSPEDAJE (VIATICOS)',
    'GASTOS FUNERARIOS'
));
