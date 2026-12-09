;;; core:lsp-install/platform.scm — see README.md.

(define lsp-install/target
  (let ((os   (platform-os))
        (arch (platform-arch)))
    (cond ((and (eq? os 'macos) (eq? arch 'aarch64)) "darwin-arm64")
          ((and (eq? os 'macos) (eq? arch 'x86_64)) "darwin-x64")
          ((and (eq? os 'linux) (eq? arch 'x86_64)) "linux-x64")
          ((and (eq? os 'windows) (eq? arch 'x86_64)) "windows-x64")
          (else #f))))

(define lsp-install/windows? (eq? (platform-os) 'windows))
