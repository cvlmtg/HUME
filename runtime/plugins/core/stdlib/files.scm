;;; core:stdlib/files.scm

(import (hume install))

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
    (run-inline-output! "curl"
                        (append (list "-fsSL") bytes (list "-o" (path-join (cwd) dest) "--" url))
                        #:cwd (plugin-dir))))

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
      (let ((lines (remove (lambda (line) (string-null? (string-trim-both line)))
                           (string-split stdout "\n"))))
        (and (> (length lines) 1)
             (apply string-append (stdlib/whitespace-words (car (cdr lines))))))
      (let ((tokens (stdlib/whitespace-words stdout)))
        (and (pair? tokens) (car tokens)))))

(define (stdlib/sha256-file path)
  (let* ((argv   (stdlib/sha256-argv (path-join (cwd) path)))
         (result (run-capture! (car argv) (cdr argv) #:cwd (plugin-dir))))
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
    (if (eq? (car extractor) 'unzip)
        (list (cdr extractor) "-o" archive "-d" dir)
        (list (cdr extractor) "-xf" archive "-C" dir))))

;;; Returns the regular files under `dir` after extraction.
(define (stdlib/extract-archive! format archive dir)
  (make-dir! dir)
  (let ((argv (stdlib/extract-argv format (path-join (cwd) archive) (path-join (cwd) dir))))
    (run-inline-output! (car argv) (cdr argv) #:cwd (plugin-dir)))
  (let* ((entries (stdlib/tree-entries dir))
         (escaping (first-path-outside dir (extracted-tree-links entries))))
    (when escaping
      (error (string-append "stdlib/extract-archive!: the archive has a symlink pointing "
                            "outside " dir ": " escaping)))
    (extracted-tree-files entries)))

;; ── call!-able functions (public API) ───────────────────────────────────────

(define-function! "stdlib/list-subdirs"
  "List a directory's subdirectories, sorted."
  stdlib/list-subdirs)

(define-function! "stdlib/whitespace-words"
  "Split a string into words at whitespace."
  stdlib/whitespace-words)

(define-function! "stdlib/download!"
  "Download a URL to a file with curl."
  stdlib/download!)

(define-function! "stdlib/verify-sha256!"
  "Raise unless a file has the given SHA-256 digest."
  stdlib/verify-sha256!)

(define-function! "stdlib/find-extractor"
  "Find the program that extracts an archive format."
  stdlib/find-extractor)

(define-function! "stdlib/extract-archive!"
  "Extract an archive into a directory."
  stdlib/extract-archive!)
