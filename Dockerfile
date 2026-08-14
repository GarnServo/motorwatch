# Base image already has Chromium + all the OS-level deps Playwright needs.
# Keep this tag's version in sync with the `playwright` version in requirements.txt.
FROM mcr.microsoft.com/playwright/python:v1.62.0-jammy

WORKDIR /app

# Install Python deps first so this layer is cached unless requirements.txt changes
COPY requirements.txt .
RUN pip install --no-cache-dir -r requirements.txt

# Belt-and-braces: make sure the Chromium build matches the installed playwright
# package exactly (the base image is usually already correct, this is just cheap insurance)
RUN playwright install --with-deps chromium

# App code
COPY . .

# Config/data files are bind-mounted at runtime (see docker-compose.yml) so they
# survive image rebuilds and aren't baked into the image. See README for the list.
EXPOSE 5000

CMD ["python", "app.py"]
