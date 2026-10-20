FROM python:3.12-slim

ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    PIP_NO_CACHE_DIR=1

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        bash ca-certificates curl git ripgrep \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /srv
COPY requirements.txt ./
RUN pip install --no-cache-dir -r requirements.txt

COPY executor_app ./executor_app
RUN chmod -R a+rX /srv/executor_app

RUN useradd --create-home --uid 1000 app \
    && mkdir -p /workspace /files \
    && chown -R app:app /workspace /files

USER app
EXPOSE 8090

CMD ["uvicorn", "executor_app.main:app", "--host", "0.0.0.0", "--port", "8090"]
