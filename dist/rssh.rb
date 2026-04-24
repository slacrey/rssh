class Rssh < Formula
  desc "Rust TUI SSH connection manager"
  homepage "https://github.com/linfeng/rssh"
  url "https://github.com/linfeng/rssh/archive/refs/tags/v0.1.0.tar.gz"
  sha256 "PLACEHOLDER"
  license "MIT"

  depends_on "rust" => :build

  def install
    system "cargo", "build", "--release"
    bin.install "target/release/rssh"
  end

  test do
    assert_match "rssh", shell_output("\#{bin}/rssh --version")
  end
end
