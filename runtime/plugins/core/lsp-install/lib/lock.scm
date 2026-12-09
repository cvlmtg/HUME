;;; core:lsp-install/lock.scm — see README.md.

;;; See docs/architecture.md's "Install lock".
(define (lsp-install/lock-path)
  (path-join (lsp-install/servers-dir) ".install-lock"))

(define (lsp-install/acquire-lock!)
  (make-dir! (lsp-install/servers-dir))
  (unless (try-lock-file! (lsp-install/lock-path))
    (error "lsp-install/acquire-lock!: another install/uninstall is already in progress")))

(define (lsp-install/release-lock!)
  (unlock-file! (lsp-install/lock-path)))

(define (lsp-install/with-lock! what thunk)
  (let ((acquired?
          (guard (err (#t (log! 'error (string-append "LSP: " (error-text err))) #f))
            (begin (lsp-install/acquire-lock!) #t))))
    (and acquired?
         (let ((ok?
                 (guard (err (#t (log! 'error (string-append "LSP: " what " failed: " (error-text err)))
                     #f))
                   (begin (thunk) #t))))
           (lsp-install/release-lock!)
           ok?))))
