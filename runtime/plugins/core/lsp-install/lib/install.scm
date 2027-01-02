;;; core:lsp-install/install.scm — see README.md.

(define (lsp-install/verify-sha256! path expected)
  (call! "stdlib/verify-sha256!" path
         (if (string-prefix? "sha256:" expected)
             (string-drop expected 7)
             expected)))

;; ── Install pipeline ──────────────────────────────────────────────────────────

(define (lsp-install/install-download! name url asset sha bin fmt dir)
  ;; `gzip -d` names the decoded file by cutting `.gz`: see docs/install.md, "Verifying and unpacking".
  (let ((archive (path-join dir (if (eq? fmt 'gz) (string-append bin ".gz") asset))))
    (call! "stdlib/download!" url archive)
    (lsp-install/verify-sha256! archive sha)
    (case fmt
      ((raw) (lsp-install/mark-executable! (list archive)))
      ((gz)
       (lsp-install/run-tool! lsp-install/dir "gzip" (list "-d" "-f" archive))
       (lsp-install/mark-executable! (list (path-join dir bin))))
      (else
       (lsp-install/mark-executable!
         (call! "stdlib/extract-archive!" (symbol->string fmt) archive dir))
       (delete-file archive)))
    (unless (file-exists? (path-join dir bin))
      (error (string-append "lsp-install/install-download!: " name
                            ": expected binary not found after unpack: " bin)))
    bin))

(define (lsp-install/managed-bin! who name dir bin-dir bin windows-suffix)
  (let ((bin-rel (string-append bin-dir "/" bin
                                (if lsp-install/windows? windows-suffix ""))))
    (unless (file-exists? (path-join dir bin-rel))
      (error (string-append "lsp-install/install-" who "!: " name
                            ": expected binary not found after " who " install: " bin-rel)))
    bin-rel))

;;; See docs/install.md's "Toolchain installs".
(define (lsp-install/run-tool! dir cmd args #:env [env '()])
  (run-inline-output! cmd args #:cwd dir #:env env))

(define (lsp-install/install-npm! name fields row dir)
  (lsp-install/run-tool! dir (if lsp-install/windows? "npm.cmd" "npm")
                         (append (list "install" "--ignore-scripts" "--prefix" dir "--")
                                 (lsp-install/ref fields 'packages)))
  (lsp-install/managed-bin! "npm" name dir "node_modules/.bin" (lsp-install/ref fields 'bin) ".cmd"))

(define (lsp-install/install-cargo! name fields row dir)
  (let ((crate   (lsp-install/ref fields 'crate))
        (version (lsp-install/ref fields 'version)))
    (lsp-install/run-tool! dir "cargo"
                           (list "install" "--locked" "--root" dir "--"
                                 (string-append crate "@" version)))
    (lsp-install/managed-bin! "cargo" name dir "bin" (lsp-install/ref fields 'bin) ".exe")))

(define (lsp-install/install-golang! name fields row dir)
  (let ((module  (lsp-install/ref fields 'module))
        (version (lsp-install/ref fields 'version)))
    (lsp-install/run-tool! dir "go"
                           (list "install" "--" (string-append module "@" version))
                           #:env (list (cons "GOBIN" (path-join dir "bin"))))
    (lsp-install/managed-bin! "go" name dir "bin" (lsp-install/ref fields 'bin) ".exe")))

(define (lsp-install/install-pypi! name fields row dir)
  (let* ((package     (lsp-install/ref fields 'package))
         (extras      (lsp-install/ref fields 'extras))
         (version     (lsp-install/ref fields 'version))
         (windows?    lsp-install/windows?)
         (python      (car (lsp-install/row-tools row)))
         (venv        (path-join dir "venv"))
         (venv-bin    (if windows? "venv/Scripts" "venv/bin"))
         (requirement (string-append package
                                     (if (null? extras)
                                         ""
                                         (string-append "[" (string-join extras ",") "]"))
                                     "==" version)))
    (lsp-install/run-tool! dir python (list "-m" "venv" venv))
    (lsp-install/run-tool! dir (path-join dir venv-bin (if windows? "python.exe" "python"))
                           (list "-m" "pip" "install" "--disable-pip-version-check"
                                 "--" requirement))
    (lsp-install/managed-bin! "pip" name dir venv-bin (lsp-install/ref fields 'bin) ".exe")))

(define (lsp-install/install-nuget! name fields row dir)
  (lsp-install/run-tool! dir "dotnet"
                         (list "tool" "install" (lsp-install/ref fields 'package)
                               "--tool-path" (path-join dir "bin")
                               "--version" (lsp-install/ref fields 'version)))
  (lsp-install/managed-bin! "dotnet" name dir "bin" (lsp-install/ref fields 'bin) ".exe"))

(define (lsp-install/install-gem! name fields row dir)
  (lsp-install/run-tool! dir (if lsp-install/windows? "gem.cmd" "gem")
                         (append (list "install" "--no-document" "--install-dir" dir
                                       "--bindir" (path-join dir "bin"))
                                 (lsp-install/ref fields 'packages)))
  (lsp-install/managed-bin! "gem" name dir "bin" (lsp-install/ref fields 'bin) ".bat"))

;; ── Running an install ────────────────────────────────────────────────────────

(define lsp-install/package-installers
  (list (list 'npm    lsp-install/install-npm!    '())
        (list 'cargo  lsp-install/install-cargo!  '())
        (list 'golang lsp-install/install-golang! '())
        (list 'pypi   lsp-install/install-pypi!   '())
        (list 'gem    lsp-install/install-gem!    '(("GEM_HOME" . ".") ("GEM_PATH" . ".")))
        (list 'nuget  lsp-install/install-nuget!  '())))

(define (lsp-install/download-kind? source)
  (memq (lsp-install/ref source 'kind) '(github generic)))

(define (lsp-install/download-row source)
  (let* ((want   (string->symbol lsp-install/target))
         (target (find (lambda (t) (eq? (list-ref t 0) want))
                        (lsp-install/ref source 'targets)))
         (asset  (list-ref target 1)))
    (if (eq? (lsp-install/ref source 'kind) 'generic)
        (cdr target)
        (list asset
              (string-append "https://github.com/" (lsp-install/ref source 'repo)
                             "/releases/download/" (lsp-install/ref source 'version)
                             "/" asset)
              (list-ref target 2)
              (list-ref target 3)))))

(define (lsp-install/download-install! name source row dir)
  (let ((download (lsp-install/download-row source)))
    (cons (lsp-install/install-download! name (list-ref download 1) (list-ref download 0)
                                         (list-ref download 2) (list-ref download 3)
                                         (lsp-install/row-fmt row) dir)
          '())))

(define (lsp-install/package-install! name source row dir)
  (let ((installer (assq (lsp-install/ref source 'kind) lsp-install/package-installers)))
    (cons ((cadr installer) name source row dir)
          (list-ref installer 2))))

(define (lsp-install/run-install! name source row dir)
  (if (lsp-install/download-kind? source)
      (lsp-install/download-install! name source row dir)
      (lsp-install/package-install! name source row dir)))

(define (lsp-install/install-server! name)
  (let* ((row     (lsp-install/target-row name))
         (blocker (lsp-install/row-blocker name row)))
    (when blocker
      (error (string-append "lsp-install/install-server!: " name ": " blocker)))
    (let ((source (lsp-install/source name)))
      (unregister-lsp-server! name)
      (let ((bin (lsp-install/build-new-install! name (lsp-install/ref source 'version)
                   (lambda (folder) (lsp-install/run-install! name source row folder))))
            (cmd (lsp-install/ref-or (lsp-install/registration name) 'command name)))
        (when (find-program cmd)
          (log! 'info (string-append "LSP: " cmd " is also on $PATH — the managed install at "
                                     bin " takes precedence")))))))
