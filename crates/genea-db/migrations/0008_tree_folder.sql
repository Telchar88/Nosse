-- Nazwa folderu drzewa na dysku (pierwszy element ścieżek osób). Dotąd wyliczana z nazwy drzewa, co po migracji z
-- wersji Windows rozjeżdżało foldery („Rodzina Wróblewskich” vs istniejący „Rodzina_Wróblewskich”).
ALTER TABLE trees ADD COLUMN folder_name TEXT NOT NULL DEFAULT '';
-- BACKFILL: z istniejących ścieżek osób bierzemy najczęstszy pierwszy element danego drzewa.
UPDATE trees SET folder_name = COALESCE((
    SELECT substr(tp.folder_path, 1, instr(tp.folder_path, '/') - 1)
      FROM tree_persons tp
     WHERE tp.tree_id = trees.id AND tp.deleted_at IS NULL AND instr(tp.folder_path, '/') > 0
     GROUP BY 1 ORDER BY COUNT(*) DESC LIMIT 1), '');