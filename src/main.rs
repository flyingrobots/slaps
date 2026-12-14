#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink())?;
    Err(std::io::Error::other("frontier not implemented"))
}
