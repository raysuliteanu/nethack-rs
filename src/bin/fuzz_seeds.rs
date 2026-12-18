//! Writes the first inputs of the `save` and `bones` fuzz targets, made by the
//! port itself, to `DIRECTORY/save/` and `DIRECTORY/bones/`, for
//! `just fuzz`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::path::PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: fuzz_seeds DIRECTORY")?,
    );
    let samples = [
        ("save", nethack_rs::fuzzing::sample_saved_game()),
        ("bones", nethack_rs::fuzzing::sample_bones()),
    ];
    for (target, sample) in samples {
        let corpus = directory.join(target);
        std::fs::create_dir_all(&corpus)?;
        std::fs::write(corpus.join("sample"), sample)?;
    }
    Ok(())
}
