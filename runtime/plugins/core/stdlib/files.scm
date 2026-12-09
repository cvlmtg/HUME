;;; core:stdlib/files.scm

;; ── Filesystem helpers (internal) ───────────────────────────────────────────
;; See README.md's "Filesystem".

(define (stdlib/list-subdirs dir)
  (filter (lambda (name) (dir? (path-join dir name)))
          (dir-entries dir)))

;; ── Downloads, digests and archives ──────────────────────────────────────────
;; See README.md's "Downloads, digests and archives".

;;; `range` is empty for the whole file, or the offset and size of the bytes to fetch.
(define (stdlib/download! url dest . range)
  (let ((bytes (cond ((null? range) '())
                     ((and (= (length range) 2)
                           (integer? (car range)) (>= (car range) 0)
                           (integer? (cadr range)) (> (cadr range) 0))
                      (list "-r" (string-append (number->string (car range)) "-"
                                                (number->string (+ (car range) (cadr range) -1)))))
                     (else (error "stdlib/download!: a range is an offset and a size, got"
                                  range)))))
    (run-inline-output! "curl" (append (list "-fsSL") bytes (list "-o" dest "--" url)))))

(define (stdlib/sha256-argv path)
  (case (platform-os)
    ((macos) (list "shasum" "-a" "256" path))
    ((windows) (list "certutil" "-hashfile" path "SHA256"))
    (else (list "sha256sum" path))))

;; ── Whitespace words ─────────────────────────────────────────────────────────
;; See README.md's "Word tokenization".

(define stdlib/non-whitespace (regex "\\S+"))
(define (stdlib/whitespace-words text)
  (map (lambda (span) (substring text (car span) (cdr span)))
       (string-matches text stdlib/non-whitespace)))

(define (stdlib/parse-sha256 stdout)
  (if (eq? (platform-os) 'windows)
      (let ((lines (filter (lambda (line) (not (equal? (string-trim-both line) "")))
                           (string-split stdout "\n"))))
        (and (> (length lines) 1)
             (apply string-append (stdlib/whitespace-words (car (cdr lines))))))
      (let ((tokens (stdlib/whitespace-words stdout)))
        (and (pair? tokens) (car tokens)))))

(define (stdlib/sha256-file path)
  (let* ((argv   (stdlib/sha256-argv path))
         (result (run-capture! (car argv) (cdr argv))))
    (unless (equal? (hashmap-ref result 'exit) 0)
      (error (string-append "stdlib/verify-sha256!: " (car argv) " failed: "
                            (string-trim-both (hashmap-ref result 'stderr)))))
    (let ((digest (stdlib/parse-sha256 (hashmap-ref result 'stdout))))
      (unless digest
        (error (string-append "stdlib/verify-sha256!: could not parse " (car argv)
                              " output: " (string-trim-both (hashmap-ref result 'stdout)))))
      (string-downcase digest))))

(define (stdlib/verify-sha256! path expected)
  (let ((expected (string-downcase expected))
        (actual (stdlib/sha256-file path)))
    (unless (equal? actual expected)
      (error (string-append "stdlib/verify-sha256!: sha256 mismatch for '" path
                            "': expected " expected ", got " actual)))))

(define-record-type <extracted-tree>
  (extracted-tree files links)
  extracted-tree?
  (files extracted-tree-files)
  (links extracted-tree-links))

(define (stdlib/tree-entries dir)
  (let walk ((dir dir) (files '()) (links '()))
    (let loop ((names (dir-entries dir)) (files files) (links links))
      (if (null? names)
          (extracted-tree files links)
          (let ((path (path-join dir (car names))))
            (cond ((symlink? path) (loop (cdr names) files (cons path links)))
                  ((dir? path)
                   (let ((sub (walk path files links)))
                     (loop (cdr names) (extracted-tree-files sub) (extracted-tree-links sub))))
                  ((file? path) (loop (cdr names) (cons path files) links))
                  (else (loop (cdr names) files links))))))))

;;; See README.md's "Downloads, digests and archives" for why Windows uses only this tar.
(define (stdlib/windows-tar)
  (let ((root (get-environment-variable "SystemRoot")))
    (and root
         (let ((tar (path-join root "System32" "tar.exe")))
           (and (file? tar) tar)))))

(define (stdlib/found kind program)
  (and program (cons kind program)))

(define (stdlib/extractor format)
  (cond
    ((not (member format '("tar" "zip")))
     (error (string-append "stdlib: no extractor for '" format "' archives")))
    ((not (eq? (platform-os) 'windows))
     (if (equal? format "zip")
         (stdlib/found 'unzip (find-program "unzip"))
         (stdlib/found 'tar (find-program "tar"))))
    (else (stdlib/found 'tar (stdlib/windows-tar)))))

(define (stdlib/find-extractor format)
  (let ((extractor (stdlib/extractor format)))
    (and extractor (cdr extractor))))

(define (stdlib/extract-argv format archive dir)
  (let ((extractor (stdlib/extractor format)))
    (unless extractor
      (error (string-append "stdlib/extract-archive!: no program that extracts " format
                            " archives was found")))
    (if (equal? (car extractor) 'unzip)
        (list (cdr extractor) "-o" archive "-d" dir)
        (list (cdr extractor) "-xf" archive "-C" dir))))

;;; Returns the regular files under `dir` after extraction.
(define (stdlib/extract-archive! format archive dir)
  (make-dir! dir)
  (let ((argv (stdlib/extract-argv format archive dir)))
    (run-inline-output! (car argv) (cdr argv)))
  (let* ((entries (stdlib/tree-entries dir))
         (escaping (first-path-outside dir (extracted-tree-links entries))))
    (when escaping
      (error (string-append "stdlib/extract-archive!: the archive has a symlink pointing "
                            "outside " dir ": " escaping)))
    (extracted-tree-files entries)))

;; ── call!-able commands (public API) ────────────────────────────────────────

(define-command! "stdlib/list-subdirs"
  "Sorted basenames of the given directory's subdirectories. Raises when the directory cannot be read, a missing one included."
  stdlib/list-subdirs)

(define-command! "stdlib/whitespace-words"
  "The words of the given string between runs of whitespace."
  stdlib/whitespace-words)

(define-command! "stdlib/download!"
  "Download the given URL to the given file with curl, raising on an HTTP error. An offset and a size after the file fetch only those bytes."
  stdlib/download!)

(define-command! "stdlib/verify-sha256!"
  "Raise unless the file at the given path has the given SHA-256, as hex in any case."
  stdlib/verify-sha256!)

(define-command! "stdlib/find-extractor"
  "The program stdlib/extract-archive! runs for the given archive format (\"tar\" or \"zip\"), or #f when there is none."
  stdlib/find-extractor)

(define-command! "stdlib/extract-archive!"
  "Extract the given archive, of the given format (\"tar\" or \"zip\"), into the given directory, creating it; raise if a symlink in it points outside that directory. Returns the extracted regular files."
  stdlib/extract-archive!)
