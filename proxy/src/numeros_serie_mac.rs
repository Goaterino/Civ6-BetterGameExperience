//! `numeros_serie` (numeros_serie.rs) sous macOS : pas encore porté. Son bit (`POL_BIT_NUMEROS_SERIE`) reste hors de
//! `POL_BITS` (version.rs) : le Mac ne l'annonce pas, et l'hôte coupe ce correctif pour tous.
//! Un portage remplace ce fichier et met le bit sur sa ligne de version.rs.

pub unsafe fn installer(_base: usize) -> Result<String, String> {
    Err("pas encore porté".into())
}
