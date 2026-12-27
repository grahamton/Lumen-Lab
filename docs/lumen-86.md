# LUMEN-86 · Choosing between looks with the same name

The [collision test](../crates/lumenlab-app/src/assistant/look_probes.rs) puts a saved look, a scene, a preset and a media asset named Oil Lamp alongside the built-in look. All four local IDs and names survive project JSON export and import in memory. Each distinct ID resolves to its expected source.

The [resolver](../crates/lumenlab-app/src/assistant.rs) checks the special name `main`, then exact local IDs, then case-insensitive local names. Local matches use saved look, scene, user preset and media order. Built-in names come last. Asking for “oil lamp” selects the saved look. The built-in has no unambiguous string selector in this example. Its internal array index could change when the catalog changes.

## Recommendation

Return a reference containing source kind and ID, with a lasting key for each built-in. Keep existing unambiguous strings working. For ambiguous names, offer the matching kinds, IDs and display names before loading anything. Resolve that choice through the existing source-specific assignment logic so shared scenes and private copies keep their behavior. No merging, renaming or deleting libraries is needed.

The experiment used a constructed project. It did not test older files, file portability or a new reference format.
