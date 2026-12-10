;;; runtime/scheme/grammars.scm — the declarations of the library (hume grammars).
;;; What this does and why: README.md, this directory.

(import (scheme base) (scheme file)
        (srfi 1) (srfi 132)
        (hume editor) (hume fs) (hume platform))
(export grammars-dir grammar-dir grammar-platform grammar-library-file
        grammar-query-file grammar-installs grammar-installed?
        installed-grammar-folders grammar-manifest grammar-manifest-ref
        mark-grammar-checked! check-grammar! register-installed-grammar!)
(begin
  ;; ── Layout ──────────────────────────────────────────────────────────────────

  ;;; Sorted, and none for a path that is not a directory.
  (define (%dir-entry-names dir)
    (if (dir? dir) (dir-entries dir) '()))

  (define (grammars-dir)
    (path-join (data-dir) "grammars"))

  (define (grammar-dir name)
    (path-join (grammars-dir) name))

  (define (grammar-platform)
    (string-append (symbol->string (platform-os)) "-" (symbol->string (platform-arch))))

  (define (%grammar-library-extension)
    (case (platform-os)
      ((macos) "dylib")
      ((windows) "dll")
      (else "so")))

  (define (grammar-library-file name)
    (string-append name "." (%grammar-library-extension)))

  (define (grammar-query-file file)
    (path-join "queries" file))

  (define (%grammar-library-path dir name)
    (path-join dir (grammar-library-file name)))

  (define (%grammar-query-path dir file)
    (path-join dir (grammar-query-file file)))

  (define (%grammar-highlights-path dir)
    (%grammar-query-path dir "highlights.scm"))

  (define (%grammar-manifest-path dir)
    (path-join dir "manifest.scm"))

  (define (%grammar-checked-path dir)
    (path-join dir "checked"))

  ;; ── Installs ────────────────────────────────────────────────────────────────
  ;; See README.md.

  (define (%grammar-install-name? entry)
    (let ((n (string->number entry)))
      (and (integer? n) (>= n 0) (equal? (number->string n) entry))))

  ;;; `name`'s install folder names, oldest first.
  (define (grammar-installs name)
    (let ((dir (grammar-dir name)))
      (list-sort (lambda (a b) (< (string->number a) (string->number b)))
                 (filter (lambda (entry)
                           (and (%grammar-install-name? entry) (dir? (path-join dir entry))))
                         (%dir-entry-names dir)))))

  ;;; `name`'s current install: its newest install folder marked checked, or #f.
  (define (%grammar-installed-folder name)
    (any (lambda (install)
           (let ((folder (path-join (grammar-dir name) install)))
             (and (file-exists? (%grammar-checked-path folder)) folder)))
         (reverse (grammar-installs name))))

  ;;; Marks the install folder `dir` as one whose grammar has loaded.
  (define (mark-grammar-checked! dir)
    (write-file! (%grammar-checked-path dir) ""))

  (define (grammar-installed? name)
    (and (%grammar-installed-folder name) #t))

  ;;; `(name . folder)` for each installed grammar of a language HUME knows, sorted by name,
  ;;; `folder` its current install.
  (define (installed-grammar-folders)
    (let ((entries (%dir-entry-names (grammars-dir))))
      (if (null? entries)
          '()
          (let ((languages (bundled-languages)))
            (filter-map (lambda (name)
                          (let ((folder (and (member name languages)
                                             (%grammar-installed-folder name))))
                            (and folder (cons name folder))))
                        entries)))))

  ;;; The parsed `manifest.scm` of the install folder `dir`.
  (define (grammar-manifest dir)
    (read-data-file (%grammar-manifest-path dir)))

  (define (grammar-manifest-ref manifest key)
    (let ((entry (and (list? manifest) (assq key manifest))))
      (unless (pair? entry)
        (error (string-append "grammar manifest has no " (symbol->string key))))
      (cdr entry)))

  ;; ── Registration ────────────────────────────────────────────────────────────
  ;; See README.md.

  ;;; The keyword and path of each optional query file `dir` holds, as arguments.
  (define (%grammar-present-queries dir)
    (append-map (lambda (kind)
                  (let ((path (%grammar-query-path dir (cdr kind))))
                    (if (file-exists? path) (list (car kind) path) '())))
                (%grammar-optional-queries)))

  (define (%grammar-symbol dir)
    (grammar-manifest-ref (grammar-manifest dir) 'symbol))

  ;;; Loads the grammar of the install folder `dir`, registering nothing.
  (define (check-grammar! name dir)
    (apply %check-grammar! name (%grammar-library-path dir name) (%grammar-symbol dir)
           (%grammar-highlights-path dir) (%grammar-present-queries dir)))

  ;;; Registers the grammar of `name`'s install folder `folder`.
  (define (register-installed-grammar! name folder)
    (apply register-grammar! name (%grammar-library-path folder name) (%grammar-symbol folder)
           (%grammar-highlights-path folder) (%grammar-present-queries folder)))

  (define (%register-installed-grammars!)
    (for-each
      (lambda (installed)
        (let ((name (car installed))
              (folder (cdr installed)))
          (guard (err (#t (log! 'warning (string-append
                                           "grammar \"" name "\" is installed but broken (" (error-text err)
                                           ") — run :plum-install-grammar " name " to repair"))))
            (register-installed-grammar! name folder))))
      (installed-grammar-folders)))

  (when (data-dir)
    (%register-installed-grammars!)))
